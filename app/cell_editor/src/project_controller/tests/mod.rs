//! Integration regressions for the production Host; no parallel author model.
use super::*;
use cell_id::IdGeneratorExt;
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
mod automation_origin_receipt_tests;
#[cfg(not(target_arch = "wasm32"))]
mod document_asset_preview;
mod embedded_behavior_tests;
mod entrypoints_tests;
mod file_manager_tests;
mod hdr_import_tests;
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
mod initial_ui_authoring_record_tests;
pub(crate) mod material_author_tests;
pub(crate) mod material_full_author_tests;
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
mod plot_series_authoring_tests;
#[cfg(feature = "memory-authoring-test")]
mod production_authoring_busy_tests;
#[cfg(feature = "memory-first-authoring")]
mod production_authoring_tests;
pub(crate) mod render_recipe_author_tests;
mod render_recipe_registration_tests;
mod save_all_tests;
mod scene_read_retry_tests;
#[cfg(feature = "memory-authoring-test")]
#[path = "support/scene_scalar_read_probe.rs"]
mod scene_scalar_read_probe;
#[cfg(feature = "memory-authoring-test")]
mod scene_source_lease_tests;
#[cfg(feature = "memory-first-authoring")]
mod scoped_save_tests;
#[cfg(feature = "memory-authoring-test")]
#[path = "session_author_tests.rs"]
mod session_author_tests;

#[test]
fn image_preview_decode_builds_rgba_thumbnail_and_preview() {
    let preview = crate::image_decode::decode_image_preview(
        include_bytes!("../../../fixtures/import-checker.png"),
        "preview.png",
    )
    .unwrap();
    assert_eq!(preview.source_size, (2, 2));
    assert_eq!((preview.thumbnail.width, preview.thumbnail.height), (2, 2));
    assert_eq!((preview.preview.width, preview.preview.height), (2, 2));
    assert_eq!(preview.thumbnail.pixels.len(), 16);
    assert_eq!(preview.preview.pixels.len(), 16);
}

#[test]
fn imported_image_is_read_as_a_revisioned_preview_and_opens_a_document_tab() {
    let (_temporary, mut controller) = controller_fixture("ImagePreview");
    let project = controller.current_project_id().unwrap();
    let initial = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: "checker.png".into(),
                bytes: include_bytes!("../../../fixtures/import-checker.png").to_vec(),
            }],
        },
    );
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    let asset = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| is_raster_asset(&asset.kind))
        .unwrap()
        .id;
    controller.set_visible_images(&[asset]);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while controller.image_preview(asset).is_none() {
        assert!(
            controller.image_preview_error(asset).is_none(),
            "image preview should decode: {:?}",
            controller.image_preview_error(asset)
        );
        let _ = controller.poll_async();
        assert!(
            std::time::Instant::now() < deadline,
            "image preview task did not complete"
        );
        std::thread::yield_now();
    }
    let preview = controller.image_preview(asset).unwrap();
    assert_eq!(preview.source_size, (2, 2));
    assert_eq!(preview.thumbnail.pixels.len(), 16);
    let opened = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::OpenPinned {
            key: asset.to_string(),
        },
    );
    assert!(opened.error_code.is_none(), "{}", opened.status);
    assert_eq!(
        controller.active_document(),
        Some((asset, EditorKind::Asset))
    );
    assert!(
        controller
            .document_catalog()
            .unwrap()
            .iter()
            .any(|(id, _, kind)| *id == asset && *kind == EditorKind::Asset)
    );
}
use cell_project::{ProjectStoreCapabilities, ProjectStoreFuture, ProjectStoreProvider};
use eui_components::{ProjectExplorerItem, ProjectExplorerItemKind};

struct FailingUserStateProvider;

impl ProjectStoreProvider for FailingUserStateProvider {
    fn capabilities(&self) -> ProjectStoreCapabilities {
        ProjectStoreCapabilities {
            persistent_user_state: true,
            ..ProjectStoreCapabilities::default()
        }
    }

    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn create_project(
        &self,
        _request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "create test project",
            })
        })
    }

    fn open_project(
        &self,
        _locator: ProjectLocator,
        _access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "open test project",
            })
        })
    }

    fn read_user_state(
        &self,
        _project: db::ProjectId,
        _key: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
        Box::pin(async { Ok(None) })
    }

    fn write_user_state(
        &self,
        _project: db::ProjectId,
        _key: &str,
        _bytes: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()> {
        Box::pin(async {
            Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::StorageUnavailable,
                "write browser state",
                "injected user-state failure",
            ))
        })
    }
}

fn complete_task(
    controller: &mut ProjectController,
    initial: ProjectControllerOutcome,
) -> ProjectControllerOutcome {
    if !controller.has_pending_operation() && !controller.has_pending_publication() {
        return initial;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(outcome) = controller.poll_async() {
            return outcome;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "project task did not complete"
        );
        std::thread::yield_now();
    }
}

pub(crate) fn controller_fixture(name: &str) -> (tempfile::TempDir, ProjectController) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join(format!("{name}.cell"));
    let mut controller = ProjectController::new();
    let initial = controller.create_project(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    let opened = complete_task(&mut controller, initial);
    assert!(opened.model_changed, "{}", opened.status);
    (temporary, controller)
}

// Tests of the project-wide Session cursor, recovery observer and scoped Save
// must exercise the corresponding provider contract. Keep controller_fixture
// on the default document project used by the workbench.
#[cfg(feature = "memory-authoring-test")]
pub(crate) fn session_controller_fixture(name: &str) -> (tempfile::TempDir, ProjectController) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join(format!("{name}.cell"));
    let mut controller = ProjectController::new();
    controller.set_isolated_user_state_provider_for_test(temporary.path().join("user-state"));
    let initial = controller.create_session_project_for_test(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none())
            && outcomes.iter().any(|outcome| outcome.model_changed),
        "{outcomes:?}"
    );
    assert!(controller.session.as_ref().unwrap().edit_cursor().is_ok());
    (temporary, controller)
}

#[cfg(not(feature = "memory-authoring-test"))]
use controller_fixture as session_controller_fixture;

fn save_fixture_before_durable_operation(controller: &mut ProjectController) {
    // Setup Save is explicit at each durable/external test boundary.
    let initial = controller.save_project();
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|result| result.error_code.is_none()),
        "fixture Setup Save failed: {outcomes:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.needs_background_poll() {
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "fixture drain: {result:?}");
        }
        assert!(
            Instant::now() < deadline,
            "fixture Setup Save did not settle"
        );
        std::thread::yield_now();
    }
    let session = controller.session.as_ref().unwrap();
    if session.document_session().is_some() {
        let state = controller.document_state_for_test();
        assert_eq!(state.saved_through, state.author);
        assert!(!state.dirty && !state.save_in_flight && !state.publication_uncertain);
        return;
    }
    #[cfg(feature = "memory-authoring-test")]
    {
        assert!(
            session
                .session_is_fully_published(
                    session.manifest().project_id,
                    session.edit_cursor().unwrap(),
                )
                .unwrap(),
            "a durable fixture must publish its real Session before proceeding"
        );
    }
}

#[cfg(feature = "memory-authoring-test")]
struct SessionFixtureAuthority {
    published: cell_project::ProjectRevision,
    cursor: cell_project::ProjectEditCursor,
    history: cell_project::ProjectHistoryState,
}

#[cfg(feature = "memory-authoring-test")]
fn session_fixture_authority(controller: &ProjectController) -> SessionFixtureAuthority {
    let session = controller.session.as_ref().unwrap();
    SessionFixtureAuthority {
        published: scene_revision(controller),
        cursor: session.edit_cursor().unwrap(),
        history: session.history_state().unwrap(),
    }
}

#[cfg(feature = "memory-authoring-test")]
fn assert_session_fixture_step(
    controller: &ProjectController,
    before: &SessionFixtureAuthority,
    steps: u64,
    undone: bool,
) {
    let after = session_fixture_authority(controller);
    assert_eq!(after.published, before.published);
    assert_eq!(after.cursor.session, before.cursor.session);
    assert_eq!(after.cursor.seq, before.cursor.seq + steps);
    if undone {
        assert_eq!(after.history.undo_len, before.history.undo_len);
        assert_eq!(after.history.redo_len, 1);
    } else {
        assert_eq!(after.history.undo_len, before.history.undo_len + 1);
        assert_eq!(after.history.redo_len, 0);
    }
}

#[cfg(feature = "memory-authoring-test")]
fn assert_session_fixture_unchanged(
    controller: &ProjectController,
    before: &SessionFixtureAuthority,
) {
    let after = session_fixture_authority(controller);
    assert_eq!(after.published, before.published);
    assert_eq!(after.cursor, before.cursor);
    assert_eq!(after.history, before.history);
}

#[cfg(feature = "memory-authoring-test")]
struct FixtureAuthorImageSource {
    binding: ProjectSessionHandle,
    binding_generation: u64,
    project: ProjectId,
    asset: AssetId,
    domain: String,
    graph: Option<String>,
}

#[cfg(feature = "memory-authoring-test")]
fn fixture_author_image_source(
    controller: &ProjectController,
    asset: AssetId,
) -> FixtureAuthorImageSource {
    let (domain, graph) = if let Some(snapshot) = controller
        .blueprint_snapshot()
        .filter(|snapshot| snapshot.asset == asset)
    {
        (
            "cell.blueprint".to_owned(),
            Some(format!("{:?}", snapshot.graph)),
        )
    } else {
        let snapshot = controller.scene_snapshot().unwrap();
        assert_eq!(snapshot.scene_asset, asset);
        ("cell.scene".to_owned(), None)
    };
    FixtureAuthorImageSource {
        binding: controller.session.as_ref().unwrap().clone(),
        binding_generation: controller.session_binding_generation,
        project: controller.current_project_id().unwrap(),
        asset,
        domain,
        graph,
    }
}

#[cfg(feature = "memory-authoring-test")]
fn observe_fixture_author_image(
    controller: &ProjectController,
    source: &FixtureAuthorImageSource,
    phase: &str,
) {
    let session = controller.session.as_ref().unwrap();
    assert!(ProjectSessionHandle::ptr_eq(session, &source.binding));
    assert_eq!(
        controller.session_binding_generation,
        source.binding_generation
    );
    assert_eq!(session.manifest().project_id, source.project);
    let published = scene_revision(controller);
    let cursor = session.edit_cursor().unwrap();
    let (document, origin) = match session.session_author_image(
        source.project,
        source.asset,
        published,
        cursor,
        16 * 1024 * 1024,
    ) {
        Ok(image) => {
            assert_eq!(image.project, source.project);
            assert_eq!(image.asset, source.asset);
            assert_eq!(image.published_revision, published);
            assert_eq!(image.cursor, cursor);
            (image.document, "CoreAuthorImage")
        }
        Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {
            // A history inverse may remove a materialized working copy. Observe
            // the authorized saved-only body explicitly, without inventing an image.
            let author = pollster::block_on(session.read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: source.project,
                    asset: source.asset,
                    expected_project_revision: published,
                    max_bytes: 16 * 1024 * 1024,
                },
                OperationContext::default(),
            ))
            .unwrap();
            assert_eq!(author.project, source.project);
            assert_eq!(author.asset, source.asset);
            assert_eq!(author.project_revision, published);
            (author.document, "AuthorReadAfterImageUnsupported")
        }
        Err(error) => panic!("author image phase={phase}: {error:?}"),
    };
    let (project, asset, snapshot_published, snapshot_cursor, revision, dirty, provenance) =
        if let Some(graph) = &source.graph {
            let snapshot = controller.blueprint_snapshot().unwrap();
            assert_eq!(&format!("{:?}", snapshot.graph), graph);
            (
                snapshot.project,
                snapshot.asset,
                snapshot.project_revision,
                snapshot.edit_cursor,
                snapshot.document_revision,
                snapshot.dirty,
                None,
            )
        } else {
            let snapshot = controller.scene_snapshot().unwrap();
            let provenance = snapshot.author_provenance().cloned();
            let snapshot_cursor = match &provenance {
                Some(scene_editor::SceneSourceProvenance::Author { author_cursor, .. }) => {
                    *author_cursor
                }
                _ => None,
            };
            (
                snapshot.project,
                snapshot.scene_asset,
                snapshot.project_revision,
                snapshot_cursor,
                snapshot.author_revision,
                snapshot.author_dirty,
                provenance,
            )
        };
    eprintln!(
        "fixture_author_image phase={phase} project={} asset={} domain={} graph={:?} binding_generation={} published={published:?} cursor={cursor:?} origin={origin} core_doc_rev={} snapshot_doc_rev={revision} core_dirty={} snapshot_dirty={dirty} source={provenance:?}",
        source.project,
        source.asset,
        document.domain,
        source.graph,
        source.binding_generation,
        document.revision,
        document.dirty,
    );
    assert_eq!(project, source.project);
    assert_eq!(asset, source.asset);
    assert_eq!(snapshot_published, published);
    assert_eq!(snapshot_cursor, Some(cursor));
    assert_eq!(document.domain, source.domain);
    assert_eq!(
        revision, document.revision,
        "snapshot/Core author revision mismatch at {phase}"
    );
    assert_eq!(dirty, document.dirty);
    if let Some(provenance) = provenance {
        assert!(matches!(
            provenance,
            scene_editor::SceneSourceProvenance::Author {
                project_revision,
                document_revision,
                dirty: source_dirty,
                author_cursor: Some(source_cursor),
                ..
            } if project_revision == published
                && document_revision == document.revision
                && source_dirty == document.dirty
                && source_cursor == cursor
        ));
    }
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(scene_revision(controller), published);
}

#[cfg(feature = "scene-demo")]
#[test]
fn demo_startup_adopts_saved_scene_without_replacing_an_open_project() {
    let temporary = tempfile::tempdir().unwrap();
    let mut controller = ProjectController::new();
    controller.provider = Some(Arc::new(DesktopProjectStoreProvider::with_user_state_root(
        temporary.path().join("state"),
    )));
    let initial = controller.create_scene_demo(ProjectCreateRequest {
        name: "Scene acceptance".into(),
        locator: Some(ProjectLocator::DesktopPath(
            temporary.path().join("demo.cell"),
        )),
    });
    let completed = drain_scene_tasks(&mut controller, initial);
    assert!(completed.iter().all(|result| result.error_code.is_none()));
    let snapshot = controller.scene_snapshot().unwrap();
    let project = snapshot.project;
    let scene = snapshot.scene_asset;
    assert_eq!(snapshot.scene.roots.len(), 2);
    assert_eq!(snapshot.projection.draws.len(), 4);
    assert!(!snapshot.author_dirty);
    assert_eq!(controller.current_project_id(), Some(project));
    assert_eq!(controller.active_scene_asset(), Some(scene));

    let other = temporary.path().join("other.cell");
    controller.create_scene_demo(ProjectCreateRequest {
        name: "must not replace".into(),
        locator: Some(ProjectLocator::DesktopPath(other.clone())),
    });
    assert!(!other.exists());
    assert!(!controller.has_pending_operation());
    assert_eq!(controller.current_project_id(), Some(project));
    assert_eq!(controller.active_scene_asset(), Some(scene));
}

#[cfg(feature = "scene-demo")]
#[test]
fn material_controller_edits_one_instance_and_preserves_history() {
    let temporary = tempfile::tempdir().unwrap();
    let mut controller = ProjectController::new();
    controller.provider = Some(Arc::new(DesktopProjectStoreProvider::with_user_state_root(
        temporary.path().join("state"),
    )));
    let path = temporary.path().join("materials.cell");
    let initial = controller.create_scene_demo(ProjectCreateRequest {
        name: "Material controller".into(),
        locator: Some(ProjectLocator::DesktopPath(path.clone())),
    });
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let snapshot = controller.scene_snapshot().unwrap();
    let asset = snapshot.scene_asset;
    let left = snapshot.scene.roots[0];
    let right = snapshot.scene.roots[1];
    let target = snapshot.material_slots(left, 1024).unwrap()[0]
        .target
        .clone();
    assert_eq!(snapshot.scene.schema_version, 1);
    controller.select_scene_entity(left);
    let revision = scene_revision(&controller);
    let options = controller.scene_material_options().unwrap();
    assert_eq!(options.len(), 2);
    let value = SceneMaterialValue::Material(cell_3d::asset::AssetRef {
        asset: options[1].0,
        revision: Some(options[1].2),
    });
    controller.select_scene_entity(right);
    assert!(
        controller
            .scene_set_material_binding(target.clone(), value)
            .error_code
            .is_some()
    );
    assert_eq!(scene_revision(&controller), revision);
    controller.select_scene_entity(left);
    let initial = controller.scene_set_material_binding(target.clone(), value);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let snapshot = controller.scene_snapshot().unwrap();
    assert_eq!(snapshot.material_slots(left, 1024).unwrap()[0].value, value);
    assert!(
        snapshot
            .material_slots(right, 1024)
            .unwrap()
            .iter()
            .all(|row| row.value == SceneMaterialValue::Inherit)
    );
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let initial = controller.scene_set_material_binding(target, value);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .material_slots(left, 1024)
            .unwrap()[0]
            .value,
        SceneMaterialValue::Inherit
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .material_slots(left, 1024)
            .unwrap()[0]
            .value,
        value
    );
    let initial = controller.scene_save();
    drain_scene_tasks(&mut controller, initial);
    assert!(controller.close_project().error_code.is_none());
    let initial = controller.open_project(ProjectSelection::NativePath(
        path.to_string_lossy().into_owned(),
    ));
    complete_task(&mut controller, initial);
    open_scene_for_test(&mut controller, asset);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .material_slots(left, 1024)
            .unwrap()[0]
            .value,
        value
    );
    assert!(!controller.scene_snapshot().unwrap().author_dirty);
}

fn browser_state_controller(
    name: &str,
    debounce: Duration,
) -> (
    tempfile::TempDir,
    db::ProjectId,
    ProjectStoreProviderHandle,
    ProjectController,
) {
    let temporary = tempfile::tempdir().unwrap();
    let user_state_root = temporary.path().join("user-state");
    std::fs::create_dir_all(&user_state_root).unwrap();
    let provider: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(user_state_root),
    );
    let session = pollster::block_on(provider.create_project(ProjectCreateRequest {
        name: name.into(),
        locator: Some(ProjectLocator::DesktopPath(
            temporary.path().join(format!("{name}.cell")),
        )),
    }))
    .unwrap();
    register_session_adapters(session.as_ref()).unwrap();
    let project = session.manifest().project_id;
    let mut controller = ProjectController {
        asset_creation: Default::default(),
        package_import_cleanup: None,
        import_unknown: None,
        package_export: None,
        runtime_export: None,
        resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
            Default::default(),
        )),
        model: model_from_session(session.as_ref()).unwrap(),
        session: Some(session),
        access_presentation: Default::default(),
        session_binding_generation: 0,
        saved_preview: None,
        open_preview_generation: 0,
        document_open_frame: None,
        document_recovery: Default::default(),
        document_directory: Default::default(),
        pending_document_history: None,
        function_package_stamp: Vec::new(),
        external_command_pending: false,
        recovery_pending: false,
        author_interaction_active: false,
        #[cfg(feature = "memory-authoring-test")]
        authoring_activation_retry: Default::default(),
        #[cfg(feature = "memory-authoring-test")]
        session_saves: ProjectTaskHost::new(),
        lifecycle: Default::default(),
        provider: Some(provider.clone()),
        tasks: ProjectTaskHost::new(),
        recent_projects: Default::default(),
        #[cfg(feature = "memory-authoring-test")]
        session_recovery: SessionRecoveryHost::default(),
        images: ImageControllerState::default(),
        asset_thumbnails: AssetThumbnailState::default(),
        material_previews: MaterialPreviewState::default(),
        author_material_previews: Default::default(),
        material_draft_previews: Default::default(),
        material_author: Default::default(),
        render_recipe_author: Default::default(),
        effect_author: Default::default(),
        recipe_previews: Default::default(),
        #[cfg(feature = "pathtrace")]
        recipe_traces: Default::default(),
        #[cfg(feature = "pathtrace")]
        model_traces: Default::default(),
        hdr_imports: Default::default(),
        model_previews: ModelPreviewState::default(),
        browser_state_writer: ProjectUserStateWriter::new(debounce),
        pending_layout_write: None,
        layout_write_completion: None,
        debug_breakpoints: Default::default(),
        browser_state_warnings: VecDeque::new(),
        browser_state_poll_pending: false,
        restored_browser_state: None,
        restored_scene_tool_state: None,
        browser_projection: BrowserProjection::Full,
        editor_registry: EditorRegistry::new(),
        active_editor: EditorKind::Scene,
        active_document: None,
        author_surface_suspended: false,
        document_metadata: Vec::new(),
        document_revision: None,
        clipboard: None,
        clipboard_generation: 0,
        verified_author_revisions: VecDeque::new(),
        scene: SceneControllerState::default(),
        scene_import_cancel: None,
        ui_author: UiControllerState::default(),
        blueprint_author: BlueprintControllerState::default(),
        blueprint_capabilities: Default::default(),
    };
    controller.bind_breakpoint_session();
    (temporary, project, provider, controller)
}

fn browser_state(marker: f32) -> ProjectBrowserViewState {
    ProjectBrowserViewState {
        browser: ProjectBrowserState {
            source_scroll_offset: [marker, marker + 1.0],
            asset_scroll_offset: [marker + 2.0, marker + 3.0],
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn scene_tool_preferences_restore_on_read_only_open_and_do_not_change_history() {
    let (temporary, project, provider, mut owner) =
        browser_state_controller("ToolsReadOnly", Duration::ZERO);
    let state = FloatingToolPanelState {
        offset: [64.0, 24.0],
        ..Default::default()
    };
    let history = owner.session.as_ref().unwrap().history_state().unwrap();
    assert!(owner.persist_scene_tool_state(project, &state).is_none());
    assert!(
        owner
            .browser_state_writer
            .flush_blocking(Duration::from_secs(2))
    );
    assert_eq!(
        owner.session.as_ref().unwrap().history_state().unwrap(),
        history
    );
    drop(owner);
    let mut reader = ProjectController::new();
    reader.provider = Some(provider.clone());
    let initial = reader.open_project_path_with_access(
        &temporary.path().join("ToolsReadOnly.cell"),
        "打开",
        ProjectAccessMode::ReadOnly,
    );
    let completed = complete_task(&mut reader, initial);
    assert!(completed.error_code.is_none(), "{}", completed.status);
    assert_eq!(reader.restored_scene_tool_state(), Some(state));
    assert!(!reader.can_modify_project());
    let changed = FloatingToolPanelState {
        offset: [72.0, 36.0],
        ..state
    };
    assert!(reader.persist_scene_tool_state(project, &changed).is_none());
    assert!(
        reader
            .browser_state_writer
            .flush_blocking(Duration::from_secs(2))
    );
    let bytes = pollster::block_on(provider.read_user_state(project, SCENE_TOOL_STATE_KEY))
        .unwrap()
        .unwrap();
    assert_eq!(decode_scene_tool_state(&bytes).unwrap(), changed);
}

#[test]
fn scene_tool_old_project_action_cannot_write_new_project_and_browser_stream_survives() {
    let (temporary, old_project, provider, mut controller) =
        browser_state_controller("ToolsOld", Duration::from_secs(60));
    let state = FloatingToolPanelState {
        offset: [32.0, 20.0],
        ..Default::default()
    };
    assert!(
        controller
            .persist_scene_tool_state(old_project, &state)
            .is_none()
    );
    assert!(controller.save_browser_state(&browser_state(7.0)).is_none());
    let next = pollster::block_on(provider.create_project(ProjectCreateRequest {
        name: "ToolsNew".into(),
        locator: Some(ProjectLocator::DesktopPath(
            temporary.path().join("ToolsNew.cell"),
        )),
    }))
    .unwrap();
    let new_project = next.manifest().project_id;
    controller.apply_task_event(ProjectTaskEvent::ProjectOpened {
        session: next,
        projects: Vec::new(),
        label: "new".into(),
        browser_state: None,
        scene_tool_state: None,
        scene_tool_warning: None,
    });
    let rejected = controller
        .persist_scene_tool_state(old_project, &state)
        .unwrap();
    assert_eq!(
        rejected.error_code,
        Some(ProjectControllerErrorCode::StaleSource)
    );
    assert!(
        controller
            .browser_state_writer
            .flush_blocking(Duration::from_secs(2))
    );
    assert!(
        pollster::block_on(provider.read_user_state(new_project, SCENE_TOOL_STATE_KEY))
            .unwrap()
            .is_none()
    );
    let old = pollster::block_on(provider.read_user_state(old_project, SCENE_TOOL_STATE_KEY))
        .unwrap()
        .unwrap();
    assert_eq!(decode_scene_tool_state(&old).unwrap(), state);
    let browser =
        pollster::block_on(provider.read_user_state(old_project, PROJECT_BROWSER_VIEW_STATE_KEY))
            .unwrap()
            .unwrap();
    assert_eq!(
        decode_browser_state(&browser)
            .unwrap()
            .browser
            .source_scroll_offset,
        [7.0, 8.0]
    );
    assert_eq!(controller.restored_scene_tool_state(), None);
}

#[test]
fn scene_tool_invalid_preferences_fall_back_and_write_failures_are_visible() {
    let (_temporary, project, provider, mut controller) =
        browser_state_controller("ToolsInvalid", Duration::ZERO);
    for bytes in [
        br#"{"schema_version":1,"state":{}}"#.to_vec(),
        br#"{"schema_id":"cell.scene-tool-state","schema_version":2,"state":{}}"#.to_vec(),
        br#"not json"#.to_vec(),
        vec![b' '; 16385],
    ] {
        pollster::block_on(provider.write_user_state(project, SCENE_TOOL_STATE_KEY, bytes))
            .unwrap();
        let (state, warning) = pollster::block_on(read_scene_tool_state(&provider, project));
        assert_eq!(state, None);
        assert!(warning.unwrap().contains("使用默认布局"));
    }
    let invalid = FloatingToolPanelState {
        offset: [f32::NAN, 0.0],
        ..Default::default()
    };
    assert!(
        controller
            .persist_scene_tool_state(project, &invalid)
            .unwrap()
            .error_code
            .is_some()
    );
    controller.provider = Some(Arc::new(FailingUserStateProvider));
    assert!(
        controller
            .persist_scene_tool_state(project, &FloatingToolPanelState::default())
            .is_none()
    );
    assert!(
        controller
            .browser_state_writer
            .flush_blocking(Duration::from_secs(2))
    );
    let warning = controller.poll_async().unwrap();
    assert!(warning.status.contains("场景工具偏好保存失败"));
    assert!(!warning.model_changed);
    assert_eq!(controller.model.state, ProjectExplorerState::Ready);
}

#[test]
fn workbench_layout_reports_failed_and_superseding_writes() {
    let (temp, mut controller) = controller_fixture("LayoutReceipts");
    let path = temp
        .path()
        .join("LayoutReceipts.cell/.cell/editor/workbench-layout.json");
    std::fs::create_dir_all(&path).unwrap();
    let layout = br#"{"layout":"final"}"#.to_vec();
    let failed = controller.queue_workbench_layout(layout.clone()).unwrap();
    assert!(controller.flush_workspace_preferences_for_close());
    assert_eq!(
        controller.take_workbench_layout_completion(),
        Some((failed, false))
    );

    std::fs::remove_dir(&path).unwrap();
    let earlier = controller.queue_workbench_layout(b"old".to_vec()).unwrap();
    assert!(controller.flush_workspace_preferences_for_close());
    let latest = controller.queue_workbench_layout(layout.clone()).unwrap();
    assert!(latest > earlier);
    assert!(controller.flush_workspace_preferences_for_close());
    assert_eq!(
        controller.take_workbench_layout_completion(),
        Some((latest, true))
    );
    assert_eq!(controller.take_workbench_layout_completion(), None);
    assert_eq!(std::fs::read(path).unwrap(), layout);
}

#[test]
fn browser_state_latest_generation_is_flushed_on_drop() {
    let (_temporary, project, provider, mut controller) =
        browser_state_controller("FlushState", Duration::from_secs(60));
    assert!(controller.save_browser_state(&browser_state(1.0)).is_none());
    assert!(controller.save_browser_state(&browser_state(9.0)).is_none());
    drop(controller);
    let bytes =
        pollster::block_on(provider.read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY))
            .unwrap()
            .unwrap();
    assert_eq!(
        decode_browser_state(&bytes)
            .unwrap()
            .browser
            .source_scroll_offset,
        [9.0, 10.0]
    );
}

#[test]
fn directory_projection_tracks_navigation_and_full_tree_mode() {
    let (_temporary, mut controller) = controller_fixture("DirectoryQuery");
    let root = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::ProjectRoot
    });
    let folder = item_key(&controller, |item| item.label == "UI");
    let root_ref = browser_entry("project", root);
    let folder_ref = browser_entry("project", folder.clone());
    let root_asset = create_asset_for_test(
        &mut controller,
        Some(&root_ref),
        ProjectAssetTemplate::Blueprint,
    );
    let folder_asset =
        create_asset_for_test(&mut controller, Some(&folder_ref), ProjectAssetTemplate::Ui);
    let mut state = ProjectBrowserState {
        current_location: Some(eui_components::ProjectBrowserLocation {
            source_id: "project".into(),
            entry_key: folder,
        }),
        ..ProjectBrowserState::default()
    };
    assert!(controller.update_browser_projection(&state));
    assert!(
        controller
            .model
            .items
            .iter()
            .any(|item| item.key == folder_asset)
    );
    assert!(
        !controller
            .model
            .items
            .iter()
            .any(|item| item.key == root_asset)
    );
    assert!(!controller.update_browser_projection(&state));
    state.asset_view_visible = false;
    assert!(controller.update_browser_projection(&state));
    assert!(
        controller
            .model
            .items
            .iter()
            .any(|item| item.key == root_asset)
    );
}

#[test]
fn only_conflict_command_status_changes_project_health() {
    let (_temporary, mut controller) = controller_fixture("CommandHealth");
    let root = ProjectEntryRef::Project {
        id: controller.session.as_ref().unwrap().manifest().project_id,
    };
    let result = pollster::block_on(controller.session.as_ref().unwrap().execute_command(
        ProjectCommand::CreateFolder {
            parent: root,
            name: "../invalid".into(),
        },
        "invalid".into(),
    ))
    .unwrap();
    for status in [
        ProjectCommandStatus::Rejected,
        ProjectCommandStatus::Unsupported,
        ProjectCommandStatus::Validated,
        ProjectCommandStatus::Conflict,
    ] {
        let mut result = result.clone();
        result.status = status;
        controller.model.state = ProjectExplorerState::Ready;
        let outcome = controller.apply_task_event(ProjectTaskEvent::CommandCompleted {
            result,
            label: "test".into(),
            effects: CommandCompletionEffects::default(),
        });
        let conflict = status == ProjectCommandStatus::Conflict;
        assert_eq!(outcome.model_changed, conflict);
        assert_eq!(
            controller.model.state,
            if conflict {
                ProjectExplorerState::Conflict
            } else {
                ProjectExplorerState::Ready
            }
        );
    }
}

#[test]
fn rejected_browser_command_keeps_scene_resident_until_an_applied_change() {
    let (_dir, mut controller, scene, _) = scene_fixture("RejectedBrowserKeepsScene");
    open_scene_for_test(&mut controller, scene);
    let accepted = controller.scene.snapshot.as_ref().unwrap().clone();
    let generation = controller.scene.generation.load(Ordering::Acquire);
    #[cfg(feature = "memory-authoring-test")]
    let authority = session_fixture_authority(&controller);
    let project = controller.current_project_id().unwrap();
    let rejected = controller.execute(
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: project },
            name: "../invalid".into(),
        },
        "无效目录",
        CommandCompletionEffects::default(),
    );
    let rejected = drain_scene_tasks(&mut controller, rejected);
    assert!(rejected.iter().any(|result| result.error_code.is_some()));
    #[cfg(feature = "memory-authoring-test")]
    assert_session_fixture_unchanged(&controller, &authority);
    assert!(Arc::ptr_eq(
        &accepted,
        controller.scene.snapshot.as_ref().unwrap()
    ));
    assert_eq!(
        controller.scene.generation.load(Ordering::Acquire),
        generation
    );
    assert!(!controller.scene.refresh_requested);
    assert!(controller.scene.error.is_none());

    let applied = controller.execute(
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: project },
            name: "Valid".into(),
        },
        "创建目录",
        CommandCompletionEffects::default(),
    );
    let applied = drain_scene_tasks(&mut controller, applied);
    assert!(
        applied.iter().all(|result| result.error_code.is_none()),
        "{applied:?}"
    );
    if controller.scene.refresh_requested {
        let refresh = controller.start_scene_refresh().unwrap_or_default();
        drain_scene_tasks(&mut controller, refresh);
    }
    #[cfg(feature = "memory-authoring-test")]
    {
        assert_session_fixture_step(&controller, &authority, 1, false);
        assert_eq!(
            controller.scene.generation.load(Ordering::Acquire),
            generation
        );
        assert!(Arc::ptr_eq(
            &accepted,
            controller.scene.snapshot.as_ref().unwrap()
        ));
        assert_eq!(
            controller.scene.snapshot.as_ref().unwrap().author_revision,
            accepted.author_revision
        );
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    assert!(controller.scene.generation.load(Ordering::Acquire) > generation);
    assert_eq!(
        controller
            .scene
            .snapshot
            .as_ref()
            .unwrap()
            .project_revision
            .value(),
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation
    );
}

#[test]
fn browser_state_failure_is_visible_without_project_conflict() {
    let (_temporary, _, _, mut controller) =
        browser_state_controller("FailedState", Duration::ZERO);
    controller.provider = Some(Arc::new(FailingUserStateProvider));
    assert!(controller.save_browser_state(&browser_state(1.0)).is_none());
    assert!(
        controller
            .browser_state_writer
            .flush_blocking(Duration::from_secs(2))
    );
    let warning = controller.poll_async().unwrap();
    assert!(warning.status.contains("状态保存失败"));
    assert!(!warning.model_changed);
    assert_eq!(controller.model.state, ProjectExplorerState::Ready);
    // Consuming the browser write failure also starts the independently bound
    // breakpoint load. Its successful receipt is not a project outcome, but it
    // must be consumed before asserting that every background lane is idle.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while controller.breakpoint_load_pending() {
        let completion = controller.poll_async();
        assert!(
            completion.is_none(),
            "unexpected background outcome: {completion:?}"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "breakpoint load did not settle: {:?}",
            controller.breakpoint_persistence_status(),
        );
        std::thread::yield_now();
    }
    assert_eq!(
        controller.breakpoint_persistence_status().phase,
        BreakpointPersistencePhase::Ready,
    );
    assert_eq!(controller.model.state, ProjectExplorerState::Ready);
    assert!(!controller.needs_background_poll());
}

#[test]
fn startup_read_only_session_opens_without_writable_adapter_registration() {
    let (temporary, owner) = controller_fixture("ReadOnly");
    let mut reader = ProjectController::new();
    let initial = reader
        .apply_startup(DesktopProjectStartup::parse(
            Some(temporary.path().join("ReadOnly.cell").as_os_str()),
            Some(std::ffi::OsStr::new("read-only")),
        ))
        .unwrap();
    let completed = complete_task(&mut reader, initial);
    assert!(completed.error_code.is_none(), "{}", completed.status);
    assert_eq!(reader.model.state, ProjectExplorerState::ReadOnly);
    assert!(!reader.model.can_undo && !reader.model.can_redo);
    for item in &reader.model.items {
        let caps = &item.capabilities;
        assert!(!caps.create && !caps.rename && !caps.duplicate && !caps.delete);
    }
    let result = pollster::block_on(
        reader
            .session
            .as_ref()
            .unwrap()
            .execute_command(ProjectCommand::Undo, "denied".into()),
    )
    .unwrap_err();
    assert_eq!(result.code(), ProjectSessionErrorCode::ReadOnly);
    drop(owner);
}

#[test]
fn startup_invalid_access_reports_error_without_opening_project() {
    let (temporary, _owner) = controller_fixture("InvalidAccess");
    let mut reader = ProjectController::new();
    assert!(
        reader
            .apply_startup(DesktopProjectStartup::parse(
                Some(temporary.path().join("InvalidAccess.cell").as_os_str()),
                Some(std::ffi::OsStr::new("readonly")),
            ))
            .is_none()
    );
    assert!(reader.session.is_none());
    assert!(!reader.needs_background_poll());
    assert_eq!(reader.model.state, ProjectExplorerState::Error);
    assert!(reader.model.message.contains("CELL_PROJECT_ACCESS"));
}

fn item_key(
    controller: &ProjectController,
    predicate: impl Fn(&ProjectExplorerItem) -> bool,
) -> String {
    controller
        .model
        .items
        .iter()
        .find(|item| predicate(item))
        .expect("project fixture item must exist")
        .key
        .clone()
}

pub(super) fn create_asset_for_test(
    controller: &mut ProjectController,
    parent: Option<&ProjectBrowserEntryRef>,
    template: ProjectAssetTemplate,
) -> String {
    let before = controller
        .model
        .items
        .iter()
        .map(|item| item.key.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let initial = controller.create_asset(parent, template);
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none())
            && outcomes.iter().any(|outcome| outcome.model_changed),
        "{outcomes:?}"
    );
    controller
        .model
        .items
        .iter()
        .find(|item| !before.contains(&item.key))
        .expect("created asset must appear in the refreshed model")
        .key
        .clone()
}

fn assert_editor_domains(session: &dyn ProjectSessionPort) {
    let names = session.registered_domain_names().unwrap();
    let actual: std::collections::BTreeSet<_> = names.iter().map(String::as_str).collect();
    let expected: std::collections::BTreeSet<_> = [
        "cell.blueprint",
        "cell.blueprint_library",
        "cell.blueprint_function_package",
        "cell.ui",
        "cell.scene",
        "cell.prefab",
        "cell.resource3d",
        "cell.import_record",
        "cell.effect",
        "cell.render_recipe",
    ]
    .into_iter()
    .collect();
    assert_eq!(actual, expected);
    assert_eq!(
        names.len(),
        expected.len(),
        "registration must stay idempotent"
    );
}

#[test]
fn managed_readonly_session_registers_query_adapters() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Readonly.cell");
    let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user"));
    drop(
        pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "Readonly".into(),
            locator: Some(ProjectLocator::DesktopPath(root.clone())),
        }))
        .unwrap(),
    );
    let session = pollster::block_on(cell_project::DesktopProjectSession::open(
        root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    register_session_adapters(&session).unwrap();
    register_session_adapters(&session).unwrap();
    assert_editor_domains(&session);
}

#[test]
fn unified_controller_fills_partial_registry_idempotently_on_one_session() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Unified.cell");
    let provider: ProjectStoreProviderHandle = Arc::new(DesktopProjectStoreProvider::new());
    let session = pollster::block_on(provider.create_project(ProjectCreateRequest {
        name: "Unified".into(),
        locator: Some(ProjectLocator::DesktopPath(root)),
    }))
    .unwrap();
    session
        .register_domain_adapter(Arc::new(blueprint_editor::BlueprintProjectAdapter::new()))
        .unwrap();
    register_session_adapters(session.as_ref()).unwrap();
    register_session_adapters(session.as_ref()).unwrap();
    assert_editor_domains(session.as_ref());
    // This fixture composes a brand new empty session by hand. Apply the same
    // explicit format initialization as the production create-project flow.
    pollster::block_on(behavior_author::initialize_new_editor_project(
        session.as_ref(),
    ))
    .unwrap();

    let mut controller = ProjectController {
        asset_creation: Default::default(),
        package_import_cleanup: None,
        import_unknown: None,
        package_export: None,
        runtime_export: None,
        resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
            Default::default(),
        )),
        model: model_from_session(session.as_ref()).unwrap(),
        session: Some(session),
        access_presentation: Default::default(),
        session_binding_generation: 0,
        saved_preview: None,
        open_preview_generation: 0,
        document_open_frame: None,
        document_recovery: Default::default(),
        document_directory: Default::default(),
        pending_document_history: None,
        function_package_stamp: Vec::new(),
        external_command_pending: false,
        recovery_pending: false,
        author_interaction_active: false,
        #[cfg(feature = "memory-authoring-test")]
        authoring_activation_retry: Default::default(),
        #[cfg(feature = "memory-authoring-test")]
        session_saves: ProjectTaskHost::new(),
        lifecycle: Default::default(),
        provider: Some(provider),
        tasks: ProjectTaskHost::new(),
        recent_projects: Default::default(),
        #[cfg(feature = "memory-authoring-test")]
        session_recovery: SessionRecoveryHost::default(),
        images: ImageControllerState::default(),
        asset_thumbnails: AssetThumbnailState::default(),
        material_previews: MaterialPreviewState::default(),
        author_material_previews: Default::default(),
        material_draft_previews: Default::default(),
        material_author: Default::default(),
        render_recipe_author: Default::default(),
        effect_author: Default::default(),
        recipe_previews: Default::default(),
        #[cfg(feature = "pathtrace")]
        recipe_traces: Default::default(),
        #[cfg(feature = "pathtrace")]
        model_traces: Default::default(),
        hdr_imports: Default::default(),
        model_previews: ModelPreviewState::default(),
        browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
        pending_layout_write: None,
        layout_write_completion: None,
        debug_breakpoints: Default::default(),
        browser_state_warnings: VecDeque::new(),
        browser_state_poll_pending: false,
        restored_browser_state: None,
        restored_scene_tool_state: None,
        browser_projection: BrowserProjection::Full,
        editor_registry: EditorRegistry::new(),
        active_editor: EditorKind::Scene,
        active_document: None,
        author_surface_suspended: false,
        document_metadata: Vec::new(),
        document_revision: None,
        clipboard: None,
        clipboard_generation: 0,
        verified_author_revisions: VecDeque::new(),
        scene: SceneControllerState::default(),
        scene_import_cancel: None,
        ui_author: UiControllerState::default(),
        blueprint_author: BlueprintControllerState::default(),
        blueprint_capabilities: Default::default(),
    };
    controller.bind_breakpoint_session();
    controller.activate_editor("editor-blueprint");
    assert_eq!(controller.active_editor, EditorKind::Blueprint);
    controller.activate_editor("editor-ui");
    assert_eq!(controller.active_editor, EditorKind::Ui);

    let root_key = controller
        .model
        .items
        .iter()
        .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
        .unwrap()
        .key
        .clone();
    for template in [
        ProjectAssetTemplate::Blueprint,
        ProjectAssetTemplate::Ui,
        ProjectAssetTemplate::Scene,
    ] {
        let parent = browser_entry(PROJECT_BROWSER_SOURCE_ID, root_key.clone());
        let initial = controller.create_asset(Some(&parent), template);
        assert!(complete_task(&mut controller, initial).model_changed);
    }
    let catalog = controller
        .session
        .as_ref()
        .unwrap()
        .current_catalog()
        .unwrap();
    assert!(
        catalog
            .assets
            .values()
            .any(|asset| asset.kind == AssetKind::Blueprint)
    );
    assert!(
        catalog
            .assets
            .values()
            .any(|asset| asset.kind == AssetKind::Custom("ui".into()))
    );
    assert!(
        catalog
            .assets
            .values()
            .any(|asset| asset.kind == AssetKind::Scene)
    );

    let blueprint_key = controller
        .model
        .items
        .iter()
        .find(|item| item.kind == ProjectExplorerItemKind::Blueprint)
        .unwrap()
        .key
        .clone();
    assert!(
        controller
            .copy_entries(
                vec![browser_entry(PROJECT_BROWSER_SOURCE_ID, blueprint_key)],
                false,
            )
            .status
            .contains("复制")
    );
    let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root_key);
    let initial = controller.paste_entries(Some(&root));
    assert!(complete_task(&mut controller, initial).model_changed);
    let initial = controller.save_project();
    let save = complete_task(&mut controller, initial);
    assert!(save.status.contains("保存项目"), "{}", save.status);
}

#[test]
fn cut_paste_clears_clipboard_after_async_success() {
    let (_temporary, mut controller) = controller_fixture("CutPasteSuccess");
    let root = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::ProjectRoot
    });
    let ui = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
    });
    let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
    let asset = create_asset_for_test(
        &mut controller,
        Some(&root),
        ProjectAssetTemplate::Blueprint,
    );
    let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
    let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());

    controller.copy_entries(vec![asset.clone()], true);
    let initial = controller.paste_entries(Some(&destination));
    assert!(controller.can_paste());
    let completed = complete_task(&mut controller, initial);

    assert!(completed.model_changed, "{}", completed.status);
    assert!(!controller.can_paste());
    assert_eq!(
        controller
            .model
            .items
            .iter()
            .find(|item| item.key == asset.entry_key)
            .and_then(|item| item.parent_key.as_deref()),
        Some(ui.as_str())
    );
}

#[test]
fn cut_paste_preserves_clipboard_after_failure() {
    let (_temporary, mut controller) = controller_fixture("CutPasteFailure");
    save_fixture_before_durable_operation(&mut controller);
    let ui = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
    });
    let ui = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

    let copied = controller.copy_entries(vec![ui.clone()], true);
    assert!(copied.error_code.is_none(), "{copied:?}");
    let target = controller.resolve_entry(&ui).unwrap();
    let destination = controller.resolve_destination(Some(&ui)).unwrap();
    assert!(matches!(&target, ProjectEntryRef::Folder { .. }));
    assert_eq!(
        destination, target,
        "fixture must move the same folder into itself"
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        let authority = session_fixture_authority(&controller);
        let session = controller.session.as_ref().unwrap().clone();
        let rejected = pollster::block_on(session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::MoveEntries {
                targets: vec![target],
                destination,
            },
            "Observe invalid folder self-move".into(),
            authority.published,
            authority.cursor,
        ))
        .unwrap();
        eprintln!("fixture_invalid_folder_move source={ui:?} receipt={rejected:?}");
        assert_eq!(
            rejected.status,
            cell_project::ProjectSessionEditStatus::Rejected
        );
        assert_eq!(rejected.published_revision, authority.published);
        assert_eq!(rejected.from, authority.cursor);
        assert_eq!(rejected.to, authority.cursor);
        assert!(rejected.changes.is_empty());
        assert_eq!(rejected.history, authority.history);
        assert_eq!(rejected.diagnostics.len(), 1);
        assert_eq!(
            rejected.diagnostics[0].code,
            ProjectErrorCode::InvalidRequest
        );
        assert_session_fixture_unchanged(&controller, &authority);
    }
    let initial = controller.paste_entries(Some(&ui));
    let completed = complete_task(&mut controller, initial);

    assert_eq!(
        completed.error_code,
        Some(ProjectControllerErrorCode::Command(
            ProjectErrorCode::InvalidRequest
        )),
        "fresh folder self-move must retain the Core InvalidRequest: {completed:?}"
    );
    assert!(controller.can_paste());
    assert_eq!(controller.model.state, ProjectExplorerState::Ready);
    assert!(!completed.model_changed);
    assert!(
        controller
            .clipboard
            .as_ref()
            .is_some_and(|clipboard| { clipboard.cut && clipboard.entries == vec![ui] })
    );
}

#[test]
fn copy_paste_preserves_clipboard_after_success() {
    let (_temporary, mut controller) = controller_fixture("CopyPasteSuccess");
    let root = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::ProjectRoot
    });
    let ui = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
    });
    let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
    let asset = create_asset_for_test(
        &mut controller,
        Some(&root),
        ProjectAssetTemplate::Blueprint,
    );
    let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
    let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

    controller.copy_entries(vec![asset.clone()], false);
    let generation = controller.clipboard.as_ref().unwrap().generation;
    let initial = controller.paste_entries(Some(&destination));
    let completed = complete_task(&mut controller, initial);

    assert!(completed.model_changed, "{}", completed.status);
    assert!(controller.can_paste());
    assert!(controller.clipboard.as_ref().is_some_and(|clipboard| {
        !clipboard.cut && clipboard.generation == generation && clipboard.entries == vec![asset]
    }));
}

#[test]
fn stale_cut_paste_completion_does_not_clear_new_clipboard() {
    let (_temporary, mut controller) = controller_fixture("StaleCutPasteCompletion");
    let root = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::ProjectRoot
    });
    let ui = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
    });
    let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
    let cut_asset = create_asset_for_test(
        &mut controller,
        Some(&root),
        ProjectAssetTemplate::Blueprint,
    );
    let copied_later =
        create_asset_for_test(&mut controller, Some(&root), ProjectAssetTemplate::Scene);
    let cut_asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, cut_asset);
    let copied_later = browser_entry(PROJECT_BROWSER_SOURCE_ID, copied_later);
    let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

    controller.copy_entries(vec![cut_asset], true);
    let stale_generation = controller.clipboard.as_ref().unwrap().generation;
    let initial = controller.paste_entries(Some(&destination));
    controller.copy_entries(vec![copied_later.clone()], false);
    let current_generation = controller.clipboard.as_ref().unwrap().generation;
    assert_ne!(current_generation, stale_generation);
    let completed = complete_task(&mut controller, initial);

    assert!(completed.model_changed, "{}", completed.status);
    assert!(controller.clipboard.as_ref().is_some_and(|clipboard| {
        !clipboard.cut
            && clipboard.generation == current_generation
            && clipboard.entries == vec![copied_later]
    }));
}

#[test]
fn invalid_destination_does_not_fallback_to_project_root() {
    let (_temporary, mut controller) = controller_fixture("StaleDestination");
    let ui = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
    });
    let ui = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());
    let asset = create_asset_for_test(&mut controller, Some(&ui), ProjectAssetTemplate::Blueprint);
    let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
    controller.copy_entries(vec![asset.clone()], true);
    let stale = browser_entry(PROJECT_BROWSER_SOURCE_ID, "folder:Missing");

    let result = controller.paste_entries(Some(&stale));

    assert_eq!(
        result.error_code,
        Some(ProjectControllerErrorCode::StaleDestination)
    );
    assert!(!controller.has_pending_operation());
    assert!(controller.can_paste());
    assert_eq!(
        controller
            .model
            .items
            .iter()
            .find(|item| item.key == asset.entry_key)
            .and_then(|item| item.parent_key.as_deref()),
        Some(ui.entry_key.as_str())
    );
}

#[test]
fn asset_destination_is_rejected_before_dispatch() {
    let (_temporary, mut controller) = controller_fixture("AssetDestination");
    let root = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::ProjectRoot
    });
    let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
    let asset = create_asset_for_test(
        &mut controller,
        Some(&root),
        ProjectAssetTemplate::Blueprint,
    );
    let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
    controller.copy_entries(vec![asset.clone()], false);

    let result = controller.paste_entries(Some(&asset));

    assert_eq!(
        result.error_code,
        Some(ProjectControllerErrorCode::InvalidDestination)
    );
    assert!(!controller.has_pending_operation());
}

#[test]
fn none_destination_uses_project_root() {
    let (_temporary, mut controller) = controller_fixture("ImplicitRoot");
    let root = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::ProjectRoot
    });

    let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint);

    assert_eq!(
        controller
            .model
            .items
            .iter()
            .find(|item| item.key == asset)
            .and_then(|item| item.parent_key.as_deref()),
        Some(root.as_str())
    );
}

#[test]
fn foreign_source_does_not_resolve_as_project_entry() {
    let (_temporary, mut controller) = controller_fixture("ForeignSource");
    let root = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::ProjectRoot
    });

    let result = controller.handle(
        "library:system",
        ProjectExplorerAction::CreateFolder { parent_key: root },
    );

    assert_eq!(
        result.error_code,
        Some(ProjectControllerErrorCode::StaleSource)
    );
    assert!(!controller.has_pending_operation());
}

#[test]
fn duplicate_with_stale_model_parent_does_not_fallback_to_root() {
    let (_temporary, mut controller) = controller_fixture("DuplicateParent");
    let ui = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
    });
    let ui_ref = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());
    let asset = create_asset_for_test(
        &mut controller,
        Some(&ui_ref),
        ProjectAssetTemplate::Blueprint,
    );
    controller
        .model
        .items
        .iter_mut()
        .find(|item| item.key == asset)
        .unwrap()
        .parent_key = Some("folder:Missing".into());

    let initial = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::Duplicate { key: asset },
    );
    let completed = complete_task(&mut controller, initial);

    assert!(completed.model_changed, "{}", completed.status);
    let duplicated = controller
        .model
        .items
        .iter()
        .filter(|item| item.kind == ProjectExplorerItemKind::Blueprint)
        .collect::<Vec<_>>();
    assert_eq!(duplicated.len(), 2);
    assert!(
        duplicated
            .iter()
            .all(|item| item.parent_key.as_deref() == Some(ui.as_str()))
    );
}

#[test]
fn provider_failures_reach_ui_with_stable_codes() {
    let temporary = tempfile::tempdir().unwrap();
    let mut controller = ProjectController::new();
    let generation = controller.application_session_generation();
    let rejected_path = temporary.path().join("invalid-extension.zip");
    let initial = controller.create_project(ProjectSelection::NativePath(
        rejected_path.to_string_lossy().into_owned(),
    ));
    let result = complete_task(&mut controller, initial);
    // The shared product lifecycle rejects this locator before Provider creation.
    assert_eq!(
        result.error_code,
        Some(ProjectControllerErrorCode::Store(
            ProjectStoreErrorCode::InvalidLocator
        ))
    );
    assert!(!rejected_path.exists());
    assert!(controller.session.is_none());
    assert_eq!(controller.application_session_generation(), generation);
    assert!(!controller.has_pending_operation());
}

#[test]
fn panicking_task_reaches_ui_and_releases_busy_gate() {
    let mut controller = ProjectController::new();
    let initial = controller.dispatch_task(
        || async {
            panic!("injected controller task panic");
            #[allow(unreachable_code)]
            ProjectTaskEvent::ExternalReloaded { changed_paths: 0 }
        },
        "正在执行测试任务…".into(),
    );
    let result = complete_task(&mut controller, initial);

    assert_eq!(
        result.error_code,
        Some(ProjectControllerErrorCode::Internal)
    );
    assert!(result.status.contains("injected controller task panic"));
    assert!(!controller.has_pending_operation());
}

#[test]
fn task_spawn_failure_reaches_ui_and_releases_busy_gate() {
    let spawner: cell_project::task_host::NativeProjectTaskSpawner =
        Arc::new(|_, _| Err(std::io::Error::other("injected controller spawn failure")));
    let mut controller = ProjectController::new();
    controller.tasks = ProjectTaskHost::with_spawner(spawner);

    let result = controller.dispatch_task(
        || async { ProjectTaskEvent::ExternalReloaded { changed_paths: 0 } },
        "正在执行测试任务…".into(),
    );

    assert_eq!(
        result.error_code,
        Some(ProjectControllerErrorCode::Internal)
    );
    assert!(result.status.contains("injected controller spawn failure"));
    assert!(!controller.has_pending_operation());
}

// Independent canonical Diff oracle. Production commands still use the Project's
// own budget and adapters; the fixture bounds its separate codec environment.
pub(crate) fn prepared_blueprint_adapter() -> blueprint_editor::BlueprintProjectAdapter {
    prepared_test_adapter(blueprint_editor::BlueprintProjectAdapter::new())
}

pub(crate) fn prepared_test_adapter<T: cell_project::ProjectDomainAdapter>(adapter: T) -> T {
    #[derive(Default)]
    struct PreparationBudget([u64; 3]);
    impl cell_project::ProjectDomainPreparationBudget for PreparationBudget {
        fn reserve(
            &mut self,
            work: u64,
            stage: u64,
            resident: u64,
        ) -> Result<(), cell_project::ProjectCommandError> {
            for (used, next) in self.0.iter_mut().zip([work, stage, resident]) {
                *used = used
                    .checked_add(next)
                    .filter(|total| *total <= 64 << 20)
                    .ok_or_else(|| {
                        cell_project::ProjectCommandError::new(
                            cell_project::ProjectErrorCode::BudgetExceeded,
                            "factory test environment budget",
                        )
                    })?;
            }
            Ok(())
        }
    }

    adapter
        .prepare_environment(&mut PreparationBudget::default())
        .unwrap();
    adapter
}

pub(super) fn settle_blueprint_fixture(
    controller: &mut ProjectController,
    initial: ProjectControllerOutcome,
) {
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(outcome) = controller.poll_async() {
            let retrying_cursor_read = matches!(
                outcome.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy
                ))
            ) && !outcome.discard_submitted_edit
                && outcome
                    .status
                    .starts_with("project session edit cursor failed")
                && controller.has_pending_author_operation();
            assert!(
                outcome.error_code.is_none() || retrying_cursor_read,
                "{outcome:?}"
            );
        }
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && !controller.document_work_pending_for_test()
            && !controller.background_read_in_flight()
            && !controller.blueprint_author_queued()
            && (controller.active_document().is_none() || controller.blueprint_snapshot().is_some())
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Blueprint fixture did not settle: {}",
            controller.source_busy_observation_for_test()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub(crate) fn drain_scene_tasks(
    controller: &mut ProjectController,
    initial: ProjectControllerOutcome,
) -> Vec<ProjectControllerOutcome> {
    let mut outcomes = vec![initial];
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while controller.has_pending_operation()
        || controller.has_pending_publication()
        || controller.document_work_pending_for_test()
        || controller.author_read_requested()
        || controller.blueprint_author_queued()
        || controller.scene.load_plan.is_some()
        || controller.background_read_in_flight()
    {
        if let Some(outcome) = controller.poll_async() {
            outcomes.push(outcome);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Scene task did not settle: last={:?}; count={}; task_pending={}; ui_status={}; scene_pending={:?}; scene_plan={}; author_read={}",
            outcomes.last(),
            outcomes.len(),
            controller.tasks.is_pending(),
            controller.ui_status(),
            controller.scene.pending,
            controller.scene.load_plan.is_some(),
            controller.author_read_requested()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    outcomes
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackgroundPollReasonForTest {
    Controller(&'static str),
    ProjectBrowserThumbnails,
}

#[derive(Debug)]
pub(crate) struct BackgroundPollObservationForTest {
    reasons: Vec<BackgroundPollReasonForTest>,
    source_reads: bool,
    thumbnail_io: bool,
    thumbnail_presentation_only: bool,
}

impl BackgroundPollObservationForTest {
    pub(crate) fn needs_thumbnail_metadata_qualification(&self) -> bool {
        !self.source_reads
            && !self.thumbnail_io
            && !self.thumbnail_presentation_only
            && matches!(
                self.reasons.as_slice(),
                [BackgroundPollReasonForTest::ProjectBrowserThumbnails]
            )
    }

    pub(crate) fn blocks_author_boundary(&self) -> bool {
        self.source_reads
            || self.thumbnail_io
            || self.reasons.iter().any(|reason| match reason {
                BackgroundPollReasonForTest::Controller(_) => true,
                BackgroundPollReasonForTest::ProjectBrowserThumbnails => {
                    !self.thumbnail_presentation_only
                }
            })
    }
}

#[test]
fn thumbnail_metadata_waiter_keeps_real_io_and_other_controller_debt_blocked() {
    let sole_metadata = || BackgroundPollObservationForTest {
        reasons: vec![BackgroundPollReasonForTest::ProjectBrowserThumbnails],
        source_reads: false,
        thumbnail_io: false,
        thumbnail_presentation_only: false,
    };
    let ready = sole_metadata();
    assert!(ready.needs_thumbnail_metadata_qualification());
    assert!(ready.blocks_author_boundary());
    for candidate in [
        BackgroundPollObservationForTest {
            source_reads: true,
            ..sole_metadata()
        },
        BackgroundPollObservationForTest {
            thumbnail_io: true,
            ..sole_metadata()
        },
        BackgroundPollObservationForTest {
            thumbnail_presentation_only: true,
            ..sole_metadata()
        },
        BackgroundPollObservationForTest {
            reasons: vec![],
            ..sole_metadata()
        },
        BackgroundPollObservationForTest {
            reasons: vec![
                BackgroundPollReasonForTest::ProjectBrowserThumbnails,
                BackgroundPollReasonForTest::Controller("publication"),
            ],
            ..sole_metadata()
        },
    ] {
        assert!(!candidate.needs_thumbnail_metadata_qualification());
        if candidate.source_reads
            || candidate.thumbnail_io
            || candidate
                .reasons
                .iter()
                .any(|r| matches!(r, BackgroundPollReasonForTest::Controller(_)))
        {
            assert!(candidate.blocks_author_boundary());
        }
    }
}

impl ProjectController {
    // Test awaiters must not read a non-blocking author cursor while a real
    // preview/thumbnail reader still owns the shared Session read gate.
    pub(crate) fn background_read_in_flight_for_test(&self) -> bool {
        self.background_read_in_flight()
    }

    pub(crate) fn document_work_pending_for_test(&self) -> bool {
        self.document_recovery.needs_poll() || self.document_directory.needs_poll()
    }

    pub(crate) fn background_poll_observation_for_test(&self) -> BackgroundPollObservationForTest {
        let mut background_reasons = vec![
            ("recent", self.recent_projects.is_pending()),
            ("document_recovery", self.document_recovery.needs_poll()),
            ("document_directory", self.document_directory.needs_poll()),
            (
                "blueprint_capabilities",
                self.blueprint_capabilities.needs_poll(),
            ),
            (
                "asset_creation_capabilities",
                self.asset_creation.needs_poll(),
            ),
            ("tasks", self.tasks.is_pending()),
            ("publication", self.session_save_pending()),
            ("runtime_export", self.runtime_export_work_pending()),
            ("author_material", self.material_author_read_requested()),
            ("author_recipe", self.render_recipe_author_read_requested()),
            ("author_effect", self.effect_author_read_requested()),
            ("queued_material", self.material_author_queued()),
            ("queued_recipe", self.render_recipe_author_queued()),
            ("queued_effect", self.effect_author_queued()),
            ("queued_scene", self.scene.queued_edit.is_some()),
            ("images", self.images.is_pending()),
            (
                "material_author_preview",
                self.author_material_previews.needs_background_poll(),
            ),
            (
                "material_draft_preview",
                self.material_draft_previews.is_pending(),
            ),
            ("material_preview", self.material_previews.is_pending()),
            ("model_preview", self.model_previews.is_pending()),
            ("recipe_preview", self.recipe_previews.is_pending()),
            ("scene_refresh", self.scene.refresh_requested),
            (
                "scene_plan",
                self.scene.load_plan.is_some() && !self.scene.payload_loading_suspended,
            ),
            ("ui_refresh", self.ui_author.refresh_requested),
            ("blueprint_refresh", self.blueprint_refresh_needed()),
            ("user_state_writer", !self.browser_state_writer.is_idle()),
            ("breakpoints", self.breakpoint_background_pending()),
            (
                "user_state_warnings",
                !self.browser_state_warnings.is_empty(),
            ),
            ("user_state_poll", self.browser_state_poll_pending),
        ];
        #[cfg(feature = "memory-authoring-test")]
        background_reasons.extend([
            ("activation", self.authoring_activation_retry_pending()),
            ("deferred_scene", self.scene.deferred_snapshot.is_some()),
            ("recovery", self.session_recovery.has_work()),
        ]);
        #[cfg(feature = "pathtrace")]
        background_reasons.extend([
            ("recipe_trace", self.recipe_traces.is_pending()),
            ("model_trace", self.model_traces.is_pending()),
        ]);
        let mut reasons = background_reasons
            .into_iter()
            .filter_map(|(name, pending)| {
                pending.then_some(BackgroundPollReasonForTest::Controller(name))
            })
            .collect::<Vec<_>>();
        if self.asset_thumbnails.needs_background_poll() {
            reasons.push(BackgroundPollReasonForTest::ProjectBrowserThumbnails);
        }
        let production_pending = self.needs_background_poll();
        if !self.blueprint_author_has_error() {
            // Without an errored Blueprint source probe these are UI-owned
            // pending handles, retired only by Controller polling. Catch a new
            // unobserved production reason instead of silently skipping it.
            assert_eq!(production_pending, !reasons.is_empty());
        } else if production_pending {
            // Error recovery probes a nonblocking Session cursor. Its worker
            // can release the gate between samples, so retain that uncertainty
            // as blocking debt rather than comparing two non-atomic queries.
            reasons.push(BackgroundPollReasonForTest::Controller(
                "source_probe_pending",
            ));
        }
        BackgroundPollObservationForTest {
            reasons,
            source_reads: self.background_read_in_flight(),
            thumbnail_io: self.asset_thumbnails.io_pending_for_test(),
            thumbnail_presentation_only: self.asset_thumbnails.presentation_only_pending_for_test(),
        }
    }

    pub(crate) fn source_busy_observation_for_test(&self) -> String {
        let background = self.background_poll_observation_for_test();
        #[cfg(feature = "memory-authoring-test")]
        let recovery = self.session_recovery.drain_observations_for_test();
        #[cfg(not(feature = "memory-authoring-test"))]
        let recovery = Vec::<String>::new();
        format!(
            "project={:?} binding={} root_pending={} author_pending={} background_reads={} background={background:?} recovery={recovery:?}",
            self.current_project_id(),
            self.session_binding_generation,
            self.has_pending_operation(),
            self.has_pending_author_operation(),
            self.background_read_in_flight(),
        )
    }
}

pub(super) fn retire_controller_for_reopen(
    controller: ProjectController,
    source: ProjectSessionHandle,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    drop(controller);
    // A consumed command receipt does not mean every native read worker has
    // dropped its captured Session. Wait for ownership, not a sleep/reopen retry,
    // and let the final real Session drop release its own write lease.
    while Arc::strong_count(&source) != 1 {
        assert!(
            Instant::now() < deadline,
            "retired controller still has {} Session owners (real process {})",
            Arc::strong_count(&source),
            std::process::id()
        );
        std::thread::yield_now();
    }
    drop(source);
}

fn scene_fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId, AssetId) {
    with_scene_assets(controller_fixture(name))
}

fn with_scene_assets(
    (temporary, mut controller): (tempfile::TempDir, ProjectController),
) -> (tempfile::TempDir, ProjectController, AssetId, AssetId) {
    let first = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
        .parse()
        .unwrap();
    let second = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
        .parse()
        .unwrap();
    (temporary, controller, first, second)
}

#[test]
fn prefab_preview_uses_saved_scene_projection_without_author_mutation() {
    let (_dir, mut controller) = controller_fixture("PrefabPreview");
    let project = controller.current_project_id().unwrap();
    let initial = controller.execute(
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project { id: project },
            name: "Preview.prefab".into(),
            kind: AssetKind::Prefab,
        },
        "创建预构建",
        CommandCompletionEffects::default(),
    );
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let session = controller.session.as_ref().unwrap().clone();
    let catalog = session.current_catalog().unwrap();
    let prefab = catalog
        .assets
        .values()
        .find(|asset| asset.kind == AssetKind::Prefab)
        .unwrap()
        .id;
    let opened = controller.open_document(project, prefab);
    let outcomes = drain_scene_tasks(&mut controller, opened);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let snapshot = controller.scene_snapshot().unwrap();
    assert_eq!(snapshot.scene_asset, prefab);
    let root = snapshot.scene.roots[0];
    let author_revision = snapshot.author_revision;
    let edited = controller.execute(
        ProjectCommand::ApplySemanticAction {
            asset: prefab,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: scene_editor::prefab_entity_ref(prefab, root),
                operation: "prefab.entity_create".parse().unwrap(),
                arguments: [(
                    "prefab.name".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("Child".into()),
                )]
                .into(),
                expected_revision: Some(author_revision),
                dry_run: false,
            },
        },
        "编辑预构建",
        CommandCompletionEffects::default(),
    );
    let outcomes = drain_scene_tasks(&mut controller, edited);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let saved = controller.save_project();
    let outcomes = drain_scene_tasks(&mut controller, saved);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let state = controller.document_state_for_test();
    assert!(!state.dirty);
    assert_eq!(state.author, state.saved_through);
    let history = controller.document_history_for_test();
    assert!(controller.request_model_preview(prefab));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while controller.model_preview_data(prefab).is_none() {
        let _ = controller.poll_async();
        assert!(
            controller.model_preview_error(prefab).is_none(),
            "{:?}",
            controller.model_preview_error(prefab)
        );
        assert!(
            std::time::Instant::now() < deadline,
            "Prefab preview did not settle"
        );
        std::thread::yield_now();
    }
    let data = controller.model_preview_data(prefab).unwrap();
    let asset_preview::model_data::ModelPreviewData::Prefab(snapshot) = data.as_ref() else {
        panic!("Prefab must use a frozen SceneResourceSnapshot");
    };
    assert_eq!(snapshot.scene_asset, prefab);
    assert_eq!(snapshot.scene.roots.len(), 1);
    assert_eq!(snapshot.scene.entities.len(), 2);
    assert_eq!(controller.document_state_for_test(), state);
    assert_eq!(controller.document_history_for_test(), history);
}

#[test]
fn glb_file_menu_accepts_explicit_project_root_without_open_scene() {
    let (_dir, mut controller) = controller_fixture("FileMenuGlbRoot");
    let project = controller.current_project_id().unwrap();
    let initial = controller.scene_import_source_into(
        crate::gltf_source::GltfSource::self_contained(scene_test_glb(), "menu.glb".into()),
        Some(ProjectEntryRef::Project { id: project }),
    );
    let results = drain_scene_tasks(&mut controller, initial);
    assert!(
        results.iter().all(|r| r.error_code.is_none()),
        "{results:?}"
    );
    assert!(controller.scene_selected_prefab().is_some());
    assert!(controller.active_scene_asset().is_none());
}

fn open_scene_for_test(controller: &mut ProjectController, asset: AssetId) {
    let initial = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::OpenPreview {
            key: asset.to_string(),
        },
    );
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(controller.active_scene_asset(), Some(asset));
    assert!(
        controller.scene_error().is_none(),
        "{}",
        controller.scene_status()
    );
    assert_eq!(controller.scene_snapshot().unwrap().scene_asset, asset);
}

#[test]
fn open_scene_documents_retain_snapshots_until_close_and_switch_without_reload() {
    let (_temporary, mut controller, first, second) = scene_fixture("SceneDocumentResidency");
    open_scene_for_test(&mut controller, first);
    let first_snapshot = controller.scene.snapshot.clone().unwrap();
    assert_eq!(controller.scene.cached_snapshots.len(), 1);

    open_scene_for_test(&mut controller, second);
    assert_eq!(controller.scene.cached_snapshots.len(), 2);
    open_scene_for_test(&mut controller, first);
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &first_snapshot
    ));
    assert!(!controller.has_pending_operation());
    assert!(controller.scene.load_plan.is_none());

    open_scene_for_test(&mut controller, second);
    controller.close_document(first);
    assert!(!controller.scene.cached_snapshots.contains_key(&first));
    assert!(controller.scene.cached_snapshots.contains_key(&second));
    assert_eq!(controller.active_scene_asset(), Some(second));
}

#[test]
fn moving_loaded_entity_keeps_residency_and_presets_and_tabs_do_not_reload() {
    use cell_3d::display::ResourceDemand;
    let (_dir, mut controller, first, second) = scene_fixture("RetainedSceneResources");
    open_scene_for_test(&mut controller, first);
    let imported = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
    let outcomes = drain_scene_tasks(&mut controller, imported);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "model import must complete before residency checks: {outcomes:?}"
    );
    let placed = controller.scene_instantiate_selected_prefab();
    let outcomes = drain_scene_tasks(&mut controller, placed);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "prefab placement must complete before residency checks: {outcomes:?}"
    );
    let original = controller.scene.snapshot.clone().unwrap();
    assert!(!original.blocks.is_empty());
    #[cfg(feature = "memory-authoring-test")]
    let (probe, checkpoint, cursor, history) = {
        controller.enable_scene_session_edits_for_test().unwrap();
        let probe =
            scene_scalar_read_probe::install_scene_scalar_read_probe(&mut controller, &original);
        let session = controller.session.as_ref().unwrap().clone();
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let model = original
            .resources
            .models
            .values()
            .next()
            .expect("loaded Model");
        let block = model
            .document
            .blocks
            .first()
            .expect("nonempty Model payload");
        let payload = pollster::block_on(session.read_resource_blob(
            cell_project::ProjectResourceBlobRequest {
                project: original.project,
                asset: model.version.asset,
                revision: model.version.revision,
                role: block.role.clone(),
                max_bytes: block.len,
                expected_project_revision: Some(original.project_revision),
            },
            OperationContext::default(),
        ))
        .unwrap();
        assert_eq!(payload.asset, model.version.asset);
        assert_eq!(payload.revision, model.version.revision);
        assert_eq!(payload.role, block.role);
        assert_eq!(payload.blob, block.blob);
        assert_eq!(db::BlobId::for_bytes(&payload.bytes), block.blob);
        assert_eq!(payload.bytes.len() as u64, block.len);
        let checkpoint = probe.checkpoint();
        assert_eq!(
            checkpoint.blob_requests, 1,
            "probe must observe the real port"
        );
        assert_eq!(checkpoint.payload_requests, 1);
        assert_eq!(checkpoint.successful_payload_bytes, block.len);
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        (probe, checkpoint, cursor, history)
    };
    let moved = controller.scene_set_translation([3., 4., 5.]);
    let deadline = Instant::now() + Duration::from_secs(10);
    assert!(moved.error_code.is_none(), "{moved:?}");
    while controller.has_pending_operation() || controller.scene.load_plan.is_some() {
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{result:?}");
            let snapshot = controller.scene_snapshot().unwrap();
            assert_eq!(
                snapshot.ready_projection().draws.len(),
                original.ready_projection().draws.len()
            );
            for (id, bytes) in &original.blocks {
                assert!(Arc::ptr_eq(bytes, &snapshot.blocks[id]));
            }
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .stats
            .resource_bytes_read,
        0
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        let observed = probe.checkpoint();
        assert_eq!(
            observed,
            checkpoint,
            "scalar IO: {:?}",
            probe.requests_since(checkpoint)
        );
        let current = controller.scene_snapshot().unwrap();
        assert_eq!(
            current.stats, original.stats,
            "loader lifetime statistics must not be reset"
        );
        assert_eq!(current.project_revision, original.project_revision);
        assert_eq!(current.author_revision, original.author_revision + 1);
        let actual = controller.session.as_ref().unwrap().edit_cursor().unwrap();
        assert_eq!(actual.session, cursor.session);
        assert_eq!(actual.seq, cursor.seq + 1);
        assert!(matches!(
            current.author_provenance(),
            Some(scene_editor::SceneSourceProvenance::Author { author_cursor: Some(source), .. }) if *source == actual
        ));
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .history_state()
                .unwrap()
                .undo_len,
            history.undo_len + 1
        );
        for (asset, model) in &original.resources.models {
            assert!(Arc::ptr_eq(model, &current.resources.models[asset]));
        }
    }
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(controller.scene_selected_entity().unwrap())
            .unwrap()
            .translation,
        [3., 4., 5.]
    );
    let baseline = controller.image_authority_for_test();
    let generation = controller.scene.generation.load(Ordering::Acquire);
    controller.set_scene_resource_demand(ResourceDemand::FULL);
    drain_scene_tasks(&mut controller, ProjectControllerOutcome::default());
    let loaded = controller.scene.snapshot.clone().unwrap();
    for demand in [
        ResourceDemand::FLAT,
        ResourceDemand::UNLIT,
        ResourceDemand::FULL,
    ] {
        controller.set_scene_resource_demand(demand);
        assert!(!controller.has_pending_operation());
        assert!(controller.scene.load_plan.is_none());
        assert!(Arc::ptr_eq(
            &loaded,
            controller.scene.snapshot.as_ref().unwrap()
        ));
    }
    assert_eq!(
        controller.scene.generation.load(Ordering::Acquire),
        generation
    );
    open_scene_for_test(&mut controller, second);
    controller.set_scene_resource_demand(ResourceDemand::FLAT);
    open_scene_for_test(&mut controller, first);
    controller.set_scene_resource_demand(ResourceDemand::UNLIT);
    // Exercise delayed background polling after activation, not just the immediate frame.
    for _ in 0..120 {
        controller.poll_async();
        assert!(!controller.scene.refresh_requested);
        assert!(controller.scene.load_plan.is_none());
        assert!(Arc::ptr_eq(
            &loaded,
            controller.scene.snapshot.as_ref().unwrap()
        ));
    }
    assert_eq!(controller.image_authority_for_test(), baseline);
}

fn place_scoped_scene_fixture(controller: &mut ProjectController) {
    let imported = controller.scene_import_glb(scene_test_glb(), "scoped.glb".into());
    let outcomes = drain_scene_tasks(controller, imported);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "scoped scene import: {outcomes:?}"
    );
    let placed = controller.scene_instantiate_selected_prefab();
    let outcomes = drain_scene_tasks(controller, placed);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "scoped scene placement: {outcomes:?}"
    );
}

#[test]
fn isolated_blueprint_property_preserves_unrelated_scene_and_display_plan_on_tab_return() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    use cell_3d::display::ResourceDemand;
    use cell_semantics::SemanticValue;
    let (_dir, mut controller, scene_asset, _) =
        with_scene_assets(controller_fixture("BlueprintSceneScopedDiff"));
    let blueprint: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, blueprint);
    drain_scene_tasks(&mut controller, opened);
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::new(30., 40.),
        },
    });
    drain_scene_tasks(&mut controller, created);
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
    save_fixture_before_durable_operation(&mut controller);

    open_scene_for_test(&mut controller, scene_asset);
    place_scoped_scene_fixture(&mut controller);
    let before = controller.scene.snapshot.as_ref().unwrap().clone();
    assert_eq!(before.demand, ResourceDemand::UNLIT);
    assert!(!before.blocks.is_empty());
    assert!(controller.scene.load_plan.is_none());
    assert!(
        controller
            .scene
            .cached_load_plans
            .get(&scene_asset)
            .is_some_and(scene_editor::SceneLoadPlan::is_complete)
    );
    let scene_generation = controller.scene.generation.load(Ordering::Acquire);
    let opened = controller.open_document(project, blueprint);
    drain_scene_tasks(&mut controller, opened);
    let before_state = controller.document_state_for_test();
    let before_history = controller.active_document_history().unwrap();
    let before_title = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node)
        .unwrap()
        .title
        .clone();
    let blueprint_revision = controller.blueprint_snapshot().unwrap().document_revision;
    let edited = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Unrelated graph title".into()),
        },
    });
    let edited = drain_scene_tasks(&mut controller, edited);
    assert!(
        edited.iter().all(|result| result.error_code.is_none()),
        "{edited:?}"
    );
    assert_eq!(
        controller.document_state_for_test().author,
        before_state.author + 1
    );
    assert_eq!(
        controller.active_document_history().unwrap().undo_len,
        before_history.undo_len + 1
    );
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        blueprint_revision + 1
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Unrelated graph title"
    );
    let undo = controller.execute(
        ProjectCommand::Undo,
        "Undo unrelated Blueprint edit",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, undo)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let current_revision = cell_project::ProjectRevision::new(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
    );
    let after_state = controller.document_state_for_test();
    assert_eq!(after_state.author, before_state.author + 2);
    assert_eq!(after_state.saved_through, before_state.saved_through);
    assert_eq!(
        controller.active_document_history().unwrap().undo_len,
        before_history.undo_len
    );
    assert_eq!(controller.active_document_history().unwrap().redo_len, 1);
    assert_eq!(
        controller
            .verified_changed_assets(project, before.project_revision, current_revision)
            .unwrap(),
        std::collections::BTreeSet::from([blueprint])
    );

    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        before_title,
        "Undo must restore the Blueprint title from before the edit"
    );
    // The inactive snapshot and completed plan must survive both receipts.
    assert_eq!(
        controller.scene.generation.load(Ordering::Acquire),
        scene_generation
    );
    assert!(Arc::ptr_eq(
        &controller.scene.cached_snapshots[&scene_asset],
        &before
    ));
    assert!(controller.scene.cached_load_plans[&scene_asset].is_complete());
    open_scene_for_test(&mut controller, scene_asset);
    let after = controller.scene.snapshot.as_ref().unwrap();
    assert_eq!(
        after.project_revision.value(),
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation
    );
    // A v3 author projection is private to its project revision. Requalify
    // the view on return, without reading unchanged immutable payloads.
    let qualified_generation = controller.scene.generation.load(Ordering::Acquire);
    let cursor = controller
        .session
        .as_ref()
        .unwrap()
        .author_cursor()
        .unwrap();
    assert!(
        matches!(after.author_provenance(), Some(scene_editor::SceneSourceProvenance::Author { author_cursor, .. }) if *author_cursor == cursor)
    );
    assert!(controller.scene.load_plan.is_none());
    assert_eq!(
        controller
            .scene
            .cached_load_plans
            .get(&scene_asset)
            .unwrap()
            .snapshot()
            .project_revision,
        after.project_revision
    );
    assert_eq!(after.author_revision, before.author_revision);
    assert_eq!(after.stats.resource_bytes_read, 0, "{:?}", after.stats);
    assert_eq!(
        after.stats.reused_resource_bytes,
        before.stats.unique_resource_bytes
    );
    assert_eq!(after.resources.models.len(), before.resources.models.len());
    for (asset, model) in &before.resources.models {
        let qualified = &after.resources.models[asset];
        assert_eq!(qualified.version.asset, model.version.asset);
        assert_eq!(qualified.document, model.document);
    }
    for (id, bytes) in &before.blocks {
        assert!(Arc::ptr_eq(bytes, &after.blocks[id]));
    }
    assert!(controller.set_scene_resource_demand(ResourceDemand::FULL));
    drain_scene_tasks(&mut controller, ProjectControllerOutcome::default());
    assert_eq!(
        controller.scene.generation.load(Ordering::Acquire),
        qualified_generation
    );
    assert_eq!(
        controller.scene.snapshot.as_ref().unwrap().demand,
        ResourceDemand::FULL
    );
    let moved = controller.scene_set_translation([2., 3., 4.]);
    assert!(moved.error_code.is_none(), "{moved:?}");
    let outcomes = drain_scene_tasks(&mut controller, moved);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(controller.scene_selected_entity().unwrap())
            .unwrap()
            .translation,
        [2., 3., 4.]
    );
}

#[test]
fn isolated_second_scene_edit_retains_first_scene_payload_and_display_plan() {
    use cell_3d::display::ResourceDemand;

    let (_temporary, mut controller, first, second) =
        with_scene_assets(session_controller_fixture("TwoSceneScopedDiff"));
    save_fixture_before_durable_operation(&mut controller);
    let project = controller.current_project_id().unwrap();
    open_scene_for_test(&mut controller, first);
    place_scoped_scene_fixture(&mut controller);
    let before = controller.scene.snapshot.as_ref().unwrap().clone();
    #[cfg(feature = "memory-authoring-test")]
    let authority = session_fixture_authority(&controller);
    assert!(!before.blocks.is_empty());
    assert_eq!(before.demand, ResourceDemand::UNLIT);
    let opened = controller.open_document(project, second);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    #[cfg(feature = "memory-authoring-test")]
    let second_revision = controller.scene_snapshot().unwrap().author_revision;
    let created = controller.scene_create_entity();
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let revision = cell_project::ProjectRevision::new(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        assert_session_fixture_step(&controller, &authority, 1, false);
        assert_eq!(revision, before.project_revision);
        assert_eq!(
            controller.scene_snapshot().unwrap().author_revision,
            second_revision + 1
        );
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    assert_eq!(
        controller.verified_changed_assets(project, before.project_revision, revision),
        Some(std::collections::BTreeSet::from([second]))
    );
    let opened = controller.open_document(project, first);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let after = controller.scene.snapshot.as_ref().unwrap();
    assert_eq!(after.project_revision, revision);
    assert!(controller.scene.load_plan.is_none());
    assert_eq!(
        controller.scene.cached_load_plans[&first]
            .snapshot()
            .project_revision,
        revision
    );
    assert_eq!(after.author_revision, before.author_revision);
    assert_eq!(after.stats, before.stats);
    for (asset, model) in &before.resources.models {
        assert!(Arc::ptr_eq(model, &after.resources.models[asset]));
    }
    for (id, bytes) in &before.blocks {
        assert!(Arc::ptr_eq(bytes, &after.blocks[id]));
    }
    let generation = controller.scene.generation.load(Ordering::Acquire);
    assert!(controller.set_scene_resource_demand(ResourceDemand::FULL));
    drain_scene_tasks(&mut controller, ProjectControllerOutcome::default());
    assert_eq!(
        controller.scene.generation.load(Ordering::Acquire),
        generation
    );
}

#[test]
fn isolated_blueprint_property_preserves_unrelated_ui_author_view_on_tab_return() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    use cell_semantics::SemanticValue;
    let (_dir, mut controller) = session_controller_fixture("BlueprintUiScopedDiff");
    // Install the observer before the first Accepted edit. Replacing its Arc
    // later would create two recovery sources over the same underlying Session.
    let author_reads = fixture_author_reads::install(&mut controller);
    // Observe Accepted edit/Undo isolation without the independent publication
    // scheduler advancing the frozen PR during this author interaction window.
    controller.set_author_interaction_active(true);
    let blueprint: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let ui_asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, blueprint);
    drain_scene_tasks(&mut controller, opened);
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::new(30., 40.),
        },
    });
    drain_scene_tasks(&mut controller, created);
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| n.template == blueprint_editor::NodeTemplate::Text)
        .unwrap()
        .id;

    let opened = controller.open_document(project, ui_asset);
    drain_scene_tasks(&mut controller, opened);
    let before = controller.ui_snapshot().unwrap().clone();
    let view_generation = controller.ui_view_generation_for_test();
    let root = before.document.as_ref().unwrap().root;
    let session = controller.session.as_ref().unwrap().clone();
    let observed = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project,
            asset: ui_asset,
            expected_project_revision: before.project_revision,
            max_bytes: 16 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(observed.project, project);
    assert_eq!(observed.asset, ui_asset);
    assert_eq!(observed.document.revision, before.document_revision);
    let ui_reads = fixture_author_reads::count(&author_reads, ui_asset);
    assert!(ui_reads > 0, "probe must observe the real UI author port");
    #[cfg(feature = "memory-authoring-test")]
    let authority = session_fixture_authority(&controller);

    let opened = controller.open_document(project, blueprint);
    drain_scene_tasks(&mut controller, opened);
    #[cfg(feature = "memory-authoring-test")]
    let author_source = fixture_author_image_source(&controller, blueprint);
    #[cfg(feature = "memory-authoring-test")]
    observe_fixture_author_image(&controller, &author_source, "before Blueprint edit");
    let before_title = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node)
        .unwrap()
        .title
        .clone();
    #[cfg(feature = "memory-authoring-test")]
    let blueprint_revision = controller.blueprint_snapshot().unwrap().document_revision;
    let edited = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Unrelated title".into()),
        },
    });
    let edited = drain_scene_tasks(&mut controller, edited);
    assert!(
        edited.iter().all(|result| result.error_code.is_none()),
        "{edited:?}"
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        observe_fixture_author_image(&controller, &author_source, "after Blueprint edit");
        assert_session_fixture_step(&controller, &authority, 1, false);
        assert_eq!(
            controller.blueprint_snapshot().unwrap().document_revision,
            blueprint_revision + 1
        );
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    let bridges = controller.verified_author_revisions.len();
    let undone = controller.execute(
        ProjectCommand::Undo,
        "Undo unrelated Blueprint title",
        CommandCompletionEffects::default(),
    );
    let undone = drain_scene_tasks(&mut controller, undone);
    assert!(
        undone.iter().all(|outcome| outcome.error_code.is_none()),
        "{undone:?}; {}",
        controller.source_busy_observation_for_test()
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        fixture_author_reads::assert_single_recovery_source(&controller);
        observe_fixture_author_image(&controller, &author_source, "after Blueprint Undo");
        assert_session_fixture_step(&controller, &authority, 2, true);
        // Undo restores the historical state version; the cursor advances separately.
        assert_eq!(
            controller.blueprint_snapshot().unwrap().document_revision,
            blueprint_revision
        );
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    assert_eq!(controller.verified_author_revisions.len(), bridges + 1);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        before_title,
        "Undo must restore the Blueprint title from before the edit"
    );
    let opened = controller.open_document(project, ui_asset);
    drain_scene_tasks(&mut controller, opened);
    let after = controller.ui_snapshot().unwrap();
    assert_eq!(controller.ui_view_generation_for_test(), view_generation);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.document, before.document);
    assert_eq!(
        fixture_author_reads::count(&author_reads, ui_asset),
        ui_reads,
        "unrelated Blueprint edit, Undo and tab return must not reread UI"
    );
    assert_eq!(
        after.project_revision.value(),
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation
    );
    assert!(!controller.has_pending_operation());
    let created = controller.ui_create_widget("Button", Some(root));
    assert!(created.error_code.is_none(), "{created:?}");
    drain_scene_tasks(&mut controller, created);
    assert!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .len()
            > 1
    );
}

#[test]
fn isolated_scene_edit_preserves_unrelated_blueprint_graph_on_tab_return() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    use cell_semantics::SemanticValue;
    let (_dir, mut controller, scene_asset, _) =
        with_scene_assets(session_controller_fixture("SceneBlueprintScopedDiff"));
    let blueprint: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, blueprint);
    drain_scene_tasks(&mut controller, opened);
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::new(10., 20.),
        },
    });
    drain_scene_tasks(&mut controller, created);
    let before = controller.blueprint_snapshot().unwrap().document.clone();
    let node = before.nodes[0].id;
    let author_revision = controller.blueprint_snapshot().unwrap().document_revision;
    #[cfg(feature = "memory-authoring-test")]
    let authority = session_fixture_authority(&controller);

    open_scene_for_test(&mut controller, scene_asset);
    #[cfg(feature = "memory-authoring-test")]
    let author_source = fixture_author_image_source(&controller, scene_asset);
    #[cfg(feature = "memory-authoring-test")]
    observe_fixture_author_image(&controller, &author_source, "before Scene edit");
    let scene_before = controller.scene_snapshot().unwrap().scene.clone();
    #[cfg(feature = "memory-authoring-test")]
    let scene_author_revision = controller.scene_snapshot().unwrap().author_revision;
    let edited = controller.scene_create_entity();
    let edited = drain_scene_tasks(&mut controller, edited);
    assert!(
        edited.iter().all(|result| result.error_code.is_none()),
        "{edited:?}"
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        observe_fixture_author_image(&controller, &author_source, "after Scene edit");
        assert_session_fixture_step(&controller, &authority, 1, false);
        assert_eq!(
            controller.scene_snapshot().unwrap().author_revision,
            scene_author_revision + 1
        );
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    assert!(!controller.verified_author_revisions.is_empty());
    #[cfg(not(feature = "memory-authoring-test"))]
    let bridges = controller.verified_author_revisions.len();
    let undone = controller.execute(
        ProjectCommand::Undo,
        "Undo unrelated Scene entity",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, undone)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        observe_fixture_author_image(&controller, &author_source, "after Scene Undo");
        assert_session_fixture_step(&controller, &authority, 2, true);
        // Undo restores the historical state version; the cursor advances separately.
        assert_eq!(
            controller.scene_snapshot().unwrap().author_revision,
            scene_author_revision
        );
    }
    assert_eq!(
        controller.scene_snapshot().unwrap().scene,
        scene_before,
        "Undo must restore the complete Scene body from before the edit"
    );
    #[cfg(not(feature = "memory-authoring-test"))]
    assert_eq!(controller.verified_author_revisions.len(), bridges + 1);
    let opened = controller.open_document(project, blueprint);
    drain_scene_tasks(&mut controller, opened);
    let after = controller.blueprint_snapshot().unwrap();
    assert!(Arc::ptr_eq(&before, &after.document));
    assert_eq!(after.document_revision, author_revision);
    assert_eq!(
        after.project_revision.value(),
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation
    );
    let edited = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Still editable".into()),
        },
    });
    assert!(edited.error_code.is_none(), "{edited:?}");
    drain_scene_tasks(&mut controller, edited);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Still editable"
    );
}

#[test]
fn scene_undo_keeps_inactive_ui_author_view_until_catalog_proof_on_return() {
    let (_dir, mut controller, scene_asset, _) = scene_fixture("SceneUndoUiScopedDiff");
    let ui_asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    open_scene_for_test(&mut controller, scene_asset);
    let created = controller.scene_create_entity();
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let opened = controller.open_document(project, ui_asset);
    drain_scene_tasks(&mut controller, opened);
    let before = controller.ui_snapshot().unwrap().clone();
    let generation = controller.ui_view_generation_for_test();
    open_scene_for_test(&mut controller, scene_asset);
    let undone = controller.execute(
        ProjectCommand::Undo,
        "Undo Scene without rebuilding UI",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, undone)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(controller.ui_view_generation_for_test(), generation);

    let opened = controller.open_document(project, ui_asset);
    drain_scene_tasks(&mut controller, opened);
    let after = controller.ui_snapshot().unwrap();
    assert_eq!(controller.ui_view_generation_for_test(), generation);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.document, before.document);
}

fn create_scene_entity_for_test(controller: &mut ProjectController) -> SceneEntityId {
    let initial = controller.scene_create_entity();
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    controller
        .scene_selected_entity()
        .expect("created entity is selected from the applied Diff")
}

fn scene_revision(controller: &ProjectController) -> cell_project::ProjectRevision {
    cell_project::ProjectRevision::new(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
    )
}

fn scene_document(
    controller: &ProjectController,
    asset: AssetId,
) -> cell_3d::document::SceneDocument {
    let session = controller.session.as_ref().unwrap();
    let document = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: scene_revision(controller),
            max_bytes: 16 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    scene_editor::SceneProjectAdapter::new()
        .decode(&document.document.bytes)
        .unwrap()
}

#[test]
fn scene_multi_selection_and_immutable_copy_are_view_only_and_do_not_cross_documents() {
    let (_temporary, mut controller, first, second) = scene_fixture("SceneBasicSelection");
    open_scene_for_test(&mut controller, first);
    let left = create_scene_entity_for_test(&mut controller);
    let right = create_scene_entity_for_test(&mut controller);
    let revision = scene_revision(&controller);
    let document = controller.scene_snapshot().unwrap().scene.clone();
    let selected = controller.select_scene_entities(vec![right, left, right], Some(left));
    assert!(selected.error_code.is_none());
    assert_eq!(controller.scene_selected_entities(), vec![right, left]);
    assert_eq!(controller.scene_selected_entity(), Some(left));
    assert_eq!(scene_revision(&controller), revision);
    assert_eq!(controller.scene_snapshot().unwrap().scene, document);
    let payload = controller.scene_copy_fragment(&[right, left]).unwrap();
    assert!(!payload.is_empty());
    assert_eq!(scene_revision(&controller), revision);
    controller.clear_scene_selection();
    assert!(controller.scene_selected_entities().is_empty());
    assert_eq!(controller.scene_selected_entity(), None);
    assert_eq!(scene_revision(&controller), revision);
    controller.select_scene_entities(vec![left, right], Some(right));
    let invalid = controller.select_scene_entities(vec![left], Some(right));
    assert!(invalid.error_code.is_some());
    assert_eq!(controller.scene_selected_entities(), vec![left, right]);
    open_scene_for_test(&mut controller, second);
    assert!(controller.scene_selected_entities().is_empty());
    assert_eq!(controller.scene_selected_entity(), None);
    let pasted = controller.scene_paste_fragment(payload, None);
    let outcomes = drain_scene_tasks(&mut controller, pasted);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(controller.scene_selected_entities().len(), 2);
    assert!(
        controller
            .scene_selected_entities()
            .iter()
            .all(|id| *id != left && *id != right)
    );
    let removed = controller.scene_delete_entity();
    let outcomes = drain_scene_tasks(&mut controller, removed);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    assert!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .is_empty()
    );
    assert!(controller.scene_selected_entities().is_empty());
}

fn gate_next_project_worker(controller: &mut ProjectController) -> Arc<std::sync::Barrier> {
    assert!(!controller.has_pending_operation());
    let gate = Arc::new(std::sync::Barrier::new(2));
    let worker_gate = gate.clone();
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(true));
    controller.tasks = ProjectTaskHost::with_spawner(Arc::new(move |_, task| {
        let gate = worker_gate.clone();
        let armed = armed.clone();
        std::thread::spawn(move || {
            // Only the submitted worker is gated; follow-up reads must settle.
            if armed.swap(false, Ordering::AcqRel) {
                gate.wait();
            }
            task();
        });
        Ok(())
    }));
    gate
}

#[test]
fn scene_identity_requires_open_and_wrong_editor_or_entity_never_mutates() {
    let (_temporary, mut controller, first, second) = scene_fixture("SceneIdentity");
    let original_revision = scene_revision(&controller);
    let opening = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::Select {
            key: first.to_string(),
        },
    );
    assert_eq!(controller.scene.browser_selection, Some(first));
    assert_eq!(
        controller.active_scene_asset(),
        Some(first),
        "single Browser selection opens the Scene editor"
    );
    assert!(controller.scene_create_entity().error_code.is_some());
    let outcomes = drain_scene_tasks(&mut controller, opening);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(scene_revision(&controller), original_revision);
    let entity = create_scene_entity_for_test(&mut controller);
    open_scene_for_test(&mut controller, second);
    let revision = scene_revision(&controller);
    assert!(controller.select_scene_entity(entity).error_code.is_some());
    assert!(
        controller
            .scene_set_translation_axis(0, 2.0)
            .error_code
            .is_some()
    );
    assert_eq!(scene_revision(&controller), revision);
    assert!(scene_document(&controller, second).entities.is_empty());
    assert!(
        scene_document(&controller, first)
            .entities
            .contains_key(&entity)
    );
    controller.activate_editor("editor-ui");
    assert!(!controller.scene_editor_active());
    assert_eq!(controller.active_scene_asset(), None);
    assert!(controller.scene_create_entity().error_code.is_some());
    assert_eq!(scene_revision(&controller), revision);
    let refreshed = controller.activate_editor("editor-scene");
    drain_scene_tasks(&mut controller, refreshed);
    assert_eq!(controller.active_scene_asset(), Some(second));
}

#[test]
fn scene_axis_edits_share_project_undo_and_saved_scene_reopens() {
    let (temporary, mut controller, first, _) = scene_fixture("SceneUndoReopen");
    open_scene_for_test(&mut controller, first);
    let entity = create_scene_entity_for_test(&mut controller);
    let initial = controller.scene_set_translation([1.0, 2.0, 3.0]);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let initial = controller.scene_set_translation_axis(0, 9.0);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        scene_document(&controller, first)
            .transform(entity)
            .unwrap()
            .translation,
        [9.0, 2.0, 3.0]
    );
    let original_history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let original_revision = scene_revision(&controller);
    assert!(
        controller
            .scene_set_translation_axis(3, 2.0)
            .error_code
            .is_some()
    );
    assert!(
        controller
            .scene_set_translation([f64::NAN, 0.0, 0.0])
            .error_code
            .is_some()
    );
    assert_eq!(scene_revision(&controller), original_revision);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        original_history
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .unwrap()
            .translation,
        [1.0, 2.0, 3.0]
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .unwrap()
            .translation,
        [9.0, 2.0, 3.0]
    );
    let initial = controller.scene_save();
    drain_scene_tasks(&mut controller, initial);
    assert!(!controller.scene_snapshot().unwrap().author_dirty);
    assert!(controller.close_project().error_code.is_none());
    assert_eq!(controller.current_project_id(), None);
    assert_eq!(controller.active_scene_asset(), None);
    assert!(controller.scene_snapshot().is_none());
    assert!(controller.scene_selected_entity().is_none());
    let initial = controller.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("SceneUndoReopen.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    let opened = complete_task(&mut controller, initial);
    assert!(opened.error_code.is_none(), "{}", opened.status);
    assert!(
        controller.active_scene_asset().is_none(),
        "reopen does not guess a Scene"
    );
    open_scene_for_test(&mut controller, first);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .unwrap()
            .translation,
        [9.0, 2.0, 3.0]
    );
    assert!(!controller.scene_snapshot().unwrap().author_dirty);
}

#[test]
fn obsolete_scene_edit_is_cancelled_before_publication_and_busy_calls_do_not_queue() {
    let (_temporary, mut controller, first, second) = scene_fixture("SceneCancel");
    open_scene_for_test(&mut controller, first);
    let revision = scene_revision(&controller);
    #[cfg(feature = "memory-authoring-test")]
    let authority = session_fixture_authority(&controller);
    let gate = gate_next_project_worker(&mut controller);
    let pending = controller.scene_create_entity();
    assert!(pending.error_code.is_none());
    assert!(controller.has_pending_operation());
    let busy = controller.scene_create_entity();
    assert_eq!(
        busy.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    let close = controller.close_project();
    assert_eq!(
        close.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    let changed = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::OpenPinned {
            key: second.to_string(),
        },
    );
    assert_eq!(controller.active_scene_asset(), Some(second));
    gate.wait();
    let outcomes = drain_scene_tasks(&mut controller, changed);
    #[cfg(feature = "memory-authoring-test")]
    {
        let cancelled = Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Cancelled,
        ));
        assert!(
            outcomes.iter().any(|result| result.error_code == cancelled),
            "{outcomes:?}"
        );
        assert!(
            outcomes
                .iter()
                .all(|result| { result.error_code.is_none() || result.error_code == cancelled }),
            "{outcomes:?}"
        );
        assert_session_fixture_unchanged(&controller, &authority);
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(scene_revision(&controller), revision);
    assert!(scene_document(&controller, first).entities.is_empty());
    assert!(scene_document(&controller, second).entities.is_empty());
    assert_eq!(controller.scene_snapshot().unwrap().scene_asset, second);
    assert!(controller.scene_selected_entity().is_none());
}

#[test]
fn scene_visual_demand_extends_inflight_plan_without_restarting_author_read() {
    use cell_3d::display::ResourceDemand;
    let (_dir, mut controller, first, _) = scene_fixture("SceneDemandGeneration");
    open_scene_for_test(&mut controller, first);
    assert_eq!(
        controller.scene_snapshot().unwrap().demand,
        ResourceDemand::UNLIT
    );
    let before = controller.image_authority_for_test();
    let started = controller.scene_refresh();
    let old_key = controller.scene_request_key().unwrap();
    let token = controller
        .scene
        .pending_read
        .as_ref()
        .unwrap()
        .1
        .token()
        .unwrap();
    assert!(controller.set_scene_resource_demand(ResourceDemand::FULL));
    assert!(!token.is_cancelled());
    assert!(controller.scene_request_is_current(old_key));
    assert!(!controller.set_scene_resource_demand(ResourceDemand::FULL));
    let results = drain_scene_tasks(&mut controller, started);
    assert!(
        results.iter().all(|o| o.error_code.is_none()),
        "{results:?}"
    );
    assert_eq!(
        controller.scene_snapshot().unwrap().demand,
        ResourceDemand::FULL
    );
    assert_eq!(controller.image_authority_for_test(), before);
}

#[test]
fn scene_read_cancellation_keeps_receipt_and_authority() {
    let (_dir, mut controller, first, _) = scene_fixture("SceneReadCancellation");
    open_scene_for_test(&mut controller, first);
    let before = controller.image_authority_for_test();
    let started = controller.scene_refresh();
    let token = controller
        .scene
        .pending_read
        .as_ref()
        .unwrap()
        .1
        .token()
        .unwrap();
    controller.invalidate_scene_snapshot();
    assert!(token.is_cancelled());
    assert!(
        controller.tasks.is_pending(),
        "cancel must not release an unconsumed root receipt"
    );
    let outcomes = drain_scene_tasks(&mut controller, started);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(controller.scene_snapshot().unwrap().scene_asset, first);
    assert!(controller.scene.pending_read.is_none());
    assert_eq!(controller.image_authority_for_test(), before);
}

#[test]
fn stale_snapshot_and_failed_snapshot_cannot_replace_the_last_successful_picture() {
    let (_temporary, mut controller, first, second) = scene_fixture("SceneSnapshotGeneration");
    open_scene_for_test(&mut controller, first);
    let accepted = controller.scene.snapshot.clone().unwrap();
    let key = controller.scene_request_key().unwrap();
    // A later request owns the generation, even when it targets the same asset again.
    controller.invalidate_scene_snapshot();
    let pending_key = controller.scene_request_key().unwrap();
    let mut wrong = (*accepted).clone();
    wrong.scene_asset = second;
    let stale = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Ok(Arc::new(wrong)),
    });
    assert!(stale.error_code.is_none());
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &accepted
    ));
    assert!(controller.scene_error().is_some());
    // A failure for the current request keeps the image but makes old properties read-only.
    controller.scene.refresh_requested = false;
    let failure = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key: pending_key,
        result: Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::NotFound,
            "test snapshot",
            "missing referenced resource",
        )),
    });
    assert!(failure.error_code.is_some());
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &accepted
    ));
    let before = scene_revision(&controller);
    assert!(controller.scene_create_entity().error_code.is_some());
    assert_eq!(scene_revision(&controller), before);
    let initial = controller.scene_refresh();
    drain_scene_tasks(&mut controller, initial);
    assert!(controller.scene_error().is_none());
    assert_eq!(controller.scene_snapshot().unwrap().scene_asset, first);
}

#[test]
fn exhausted_busy_scene_read_releases_pending_and_manual_refresh_keeps_authority() {
    let (_temporary, mut controller, first, _) = scene_fixture("SceneSnapshotBusyRetry");
    save_fixture_before_durable_operation(&mut controller);
    open_scene_for_test(&mut controller, first);
    let accepted = controller.scene.snapshot.clone().unwrap();
    controller.invalidate_scene_snapshot();
    let key = controller.scene_request_key().unwrap();
    controller.scene.refresh_requested = false;
    let busy = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            "read resource blob",
            "concurrent thumbnail read",
        )),
    });
    assert!(busy.error_code.is_some());
    assert!(!controller.scene.refresh_requested);
    assert!(!controller.has_pending_operation());
    assert!(!controller.needs_background_poll());
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &accepted
    ));
    let before = controller.image_authority_for_test();
    let initial = controller.scene_refresh();
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    assert!(controller.scene_error().is_none());
    assert_eq!(controller.scene_snapshot().unwrap().scene_asset, first);
    assert_eq!(controller.image_authority_for_test(), before);
}

#[test]
fn snapshot_completed_at_an_older_project_revision_is_reloaded_before_editing() {
    let (_temporary, mut controller, first, _) = scene_fixture("SceneRevision");
    save_fixture_before_durable_operation(&mut controller);
    open_scene_for_test(&mut controller, first);
    let accepted = controller.scene.snapshot.clone().unwrap();
    let key = controller.scene_request_key().unwrap();
    let session = controller.session.as_ref().unwrap().clone();
    let result = pollster::block_on(session.execute_command(
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: key.project },
            name: "Later".into(),
        },
        "external committed change".into(),
    ))
    .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
    let rejected = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Ok(accepted.clone()),
    });
    assert!(controller.scene_error().is_some());
    assert!(controller.scene.refresh_requested);
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &accepted
    ));
    drain_scene_tasks(&mut controller, rejected);
    assert_eq!(
        controller.scene_snapshot().unwrap().project_revision,
        result.revision
    );
    assert!(controller.scene_error().is_none());
}

#[test]
fn already_published_edit_is_consumed_after_switch_without_selecting_in_the_wrong_scene() {
    let (_temporary, mut controller, first, second) = scene_fixture("ScenePublished");
    save_fixture_before_durable_operation(&mut controller);
    open_scene_for_test(&mut controller, first);
    let key = controller.scene_request_key().unwrap();
    let session = controller.session.as_ref().unwrap().clone();
    // Hold a real applied result until after the editor has moved to another Scene.
    let plan = pollster::block_on(scene_editor::prepare_scene_edit(
        session.as_ref(),
        SceneEditTarget {
            project: key.project,
            scene: first,
            expected_project_revision: scene_revision(&controller),
        },
        SceneEditRequest::CreateEntity {
            parent: None,
            name: "Published".into(),
        },
        "Published test",
        &mut cell_id::SystemIdGenerator,
        OperationContext::default(),
    ))
    .unwrap()
    .unwrap();
    let result = pollster::block_on(session.apply_prepared(plan)).unwrap();
    let entity = scene_editor::created_scene_entity(&result, first).unwrap();
    controller.scene.asset = Some(second);
    controller.scene.selection.clear();
    controller.invalidate_scene_snapshot();
    let output = controller.apply_task_event(ProjectTaskEvent::SceneEditCompleted {
        key,
        label: "Published test".into(),
        select_created: true,
        result: Ok(Some(result)),
    });
    assert!(
        output.model_changed,
        "published Diff must still refresh Browser and History"
    );
    assert!(controller.can_undo());
    drain_scene_tasks(&mut controller, output);
    assert_eq!(controller.active_scene_asset(), Some(second));
    assert_eq!(controller.scene_selected_entity(), None);
    assert!(
        scene_document(&controller, first)
            .entities
            .contains_key(&entity)
    );
    assert!(scene_document(&controller, second).entities.is_empty());
    let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    drain_scene_tasks(&mut controller, undo);
    assert!(scene_document(&controller, first).entities.is_empty());
    assert_eq!(controller.active_scene_asset(), Some(second));
}

#[test]
fn closing_and_switching_projects_clear_all_scene_identities_and_old_completions() {
    let (_temporary, mut controller, first, _) = scene_fixture("SceneProjectSwitch");
    open_scene_for_test(&mut controller, first);
    create_scene_entity_for_test(&mut controller);
    let old_key = controller.scene_request_key().unwrap();
    let old_snapshot = controller.scene.snapshot.clone().unwrap();
    let second_project = tempfile::tempdir().unwrap();
    let opened = controller.create_project(ProjectSelection::NativePath(
        second_project
            .path()
            .join("Other.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    let completed = complete_task(&mut controller, opened);
    assert!(completed.error_code.is_none(), "{}", completed.status);
    assert_ne!(controller.current_project_id(), Some(old_key.project));
    assert!(controller.active_scene_asset().is_none());
    assert!(controller.scene_selected_entity().is_none());
    assert!(controller.scene_selected_prefab().is_none());
    assert!(controller.scene_snapshot().is_none());
    controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key: old_key,
        result: Ok(old_snapshot),
    });
    assert!(controller.scene_snapshot().is_none());
    assert!(controller.scene_error().is_none());
}
#[test]
fn scene_progressive_batches_publish_descriptors_then_residency_without_author_edits() {
    let (_temporary, mut controller, scene, _) = scene_fixture("ProgressiveSceneController");
    open_scene_for_test(&mut controller, scene);
    let import = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
    drain_scene_tasks(&mut controller, import);
    let place = controller.scene_instantiate_selected_prefab();
    drain_scene_tasks(&mut controller, place);
    assert!(!controller.scene_snapshot().unwrap().blocks.is_empty());
    let authority = controller.image_authority_for_test();
    // This test exercises a cold load; retained plans are covered separately.
    controller.scene.cached_load_plans.clear();
    controller.invalidate_scene_snapshot();
    controller.start_scene_refresh().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut saw_descriptors = false;
    let mut generations = Vec::new();
    loop {
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{result:?}");
            if let Some(snapshot) = controller.scene_snapshot() {
                generations.push(snapshot.residency_generation);
                if snapshot.residency_generation == 0 && controller.scene.load_plan.is_some() {
                    saw_descriptors = true;
                    assert!(!snapshot.projection.draws.is_empty());
                    assert!(snapshot.ready_projection().draws.is_empty());
                    assert!(snapshot.blocks.is_empty());
                    assert!(
                        !controller.has_pending_operation(),
                        "payload queue must not own root author admission between batches"
                    );
                }
            }
        }
        if !controller.has_pending_operation() && controller.scene.load_plan.is_none() {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(saw_descriptors);
    assert!(generations.iter().any(|generation| *generation > 0));
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .ready_projection()
            .draws
            .len(),
        1
    );
    assert_eq!(controller.image_authority_for_test(), authority);
    assert!(controller.scene.pending_read.is_none());
    assert!(controller.scene.load_context.is_none());
}

#[test]
fn progressive_scene_generation_cancels_between_batches_and_author_command_keeps_priority() {
    let (_temporary, mut controller, scene, _) = scene_fixture("ProgressiveSceneAuthorPriority");
    open_scene_for_test(&mut controller, scene);
    let import = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
    drain_scene_tasks(&mut controller, import);
    let place = controller.scene_instantiate_selected_prefab();
    drain_scene_tasks(&mut controller, place);
    controller.scene.cached_load_plans.clear();
    controller.invalidate_scene_snapshot();
    controller.start_scene_refresh().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.scene.load_plan.is_none() {
        controller.poll_async();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let token = controller
        .scene
        .load_context
        .as_ref()
        .unwrap()
        .cancellation
        .clone();
    let before = controller.scene_snapshot().unwrap().scene.entities.len();
    controller.set_scene_payload_loading_suspended(true);
    assert!(controller.poll_async().is_none());
    assert!(!controller.tasks.is_pending());
    assert!(controller.scene.load_plan.is_some());
    assert!(!controller.has_pending_author_operation());
    controller.set_scene_payload_loading_suspended(false);
    let command = controller.scene_create_entity();
    assert!(command.error_code.is_none());
    assert!(
        controller.has_pending_author_operation(),
        "submitted author command must never be classified as disposable payload IO"
    );
    let outcomes = drain_scene_tasks(&mut controller, command);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    assert!(
        token.is_cancelled(),
        "author change must cancel the old residency generation"
    );
    assert_eq!(
        controller.scene_snapshot().unwrap().scene.entities.len(),
        before + 1
    );
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .ready_projection()
            .draws
            .len(),
        1
    );
}

fn scene_test_glb() -> Vec<u8> {
    let mut json = serde_json::to_vec(&serde_json::json!({
            "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
            "nodes":[{"mesh":0}], "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
            "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1.0]}}],
            "buffers":[{"byteLength":36}], "bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
        })).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let bin: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let mut bytes = Vec::new();
    bytes.extend(b"glTF");
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend(((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(0x4E4F534A_u32.to_le_bytes());
    bytes.extend(json);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(0x004E4942_u32.to_le_bytes());
    bytes.extend(bin);
    bytes
}

#[test]
fn scene_import_selects_only_its_new_prefab_and_never_implicitly_places_it() {
    let (_temporary, mut controller, first, _) = scene_fixture("SceneImport");
    open_scene_for_test(&mut controller, first);
    let initial = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    let first_prefab = controller.scene_selected_prefab().unwrap();
    assert_eq!(controller.active_scene_asset(), Some(first));
    assert!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .is_empty()
    );
    let initial = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    let second_prefab = controller.scene_selected_prefab().unwrap();
    assert_ne!(first_prefab, second_prefab);
    assert_eq!(controller.active_scene_asset(), Some(first));
    assert!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .is_empty()
    );
    let revision = scene_revision(&controller);
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let invalid = controller.scene_import_glb(vec![0; 12], "invalid.glb".into());
    let outcomes = drain_scene_tasks(&mut controller, invalid);
    assert!(outcomes.iter().any(|outcome| outcome.error_code.is_some()));
    assert_eq!(controller.scene_selected_prefab(), Some(second_prefab));
    assert_eq!(scene_revision(&controller), revision);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
    let placed = controller.scene_instantiate_selected_prefab();
    let outcomes = drain_scene_tasks(&mut controller, placed);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
    let entity = controller.scene_selected_entity().unwrap();
    let document = scene_document(&controller, first);
    assert_eq!(
        document.entities[&entity]
            .prefab_source
            .as_ref()
            .unwrap()
            .prefab,
        second_prefab
    );
    // Selecting a Model must remove the previous Prefab intent rather than reusing it.
    let model = controller
        .session
        .as_ref()
        .unwrap()
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == AssetKind::Model)
        .unwrap()
        .id;
    controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::Select {
            key: model.to_string(),
        },
    );
    assert_eq!(controller.scene_selected_prefab(), None);
    let revision = scene_revision(&controller);
    assert!(
        controller
            .scene_instantiate_selected_prefab()
            .error_code
            .is_some()
    );
    assert_eq!(scene_revision(&controller), revision);
}

#[test]
fn folder_3d_import_publishes_assets_in_captured_folder_and_rejects_stale_target() {
    let (temporary, mut controller, _, _) = scene_fixture("Folder3dImport");
    let folder_key = item_key(&controller, |item| {
        item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
    });
    let folder = browser_entry(PROJECT_BROWSER_SOURCE_ID, folder_key);
    let (project, destination) = controller.scene_import_target(&folder).unwrap();
    assert_eq!(controller.current_project_id(), Some(project));
    assert!(matches!(destination, ProjectEntryRef::Folder { .. }));

    let initial = controller.scene_import_source_into(
        crate::gltf_source::GltfSource::self_contained(scene_test_glb(), "triangle.glb".into()),
        Some(destination.clone()),
    );
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|result| result.error_code.is_none()),
        "{outcomes:?}"
    );
    assert!(outcomes.iter().any(|result| result.scene_import_completed));
    let prefab = controller.scene_selected_prefab().unwrap();
    let snapshot = controller
        .session
        .as_ref()
        .unwrap()
        .current_explorer_snapshot()
        .unwrap();
    let imported_parent = snapshot
        .entries
        .iter()
        .find(|entry| entry.key == ProjectEntryRef::Asset { id: prefab })
        .unwrap()
        .parent
        .clone()
        .unwrap();
    assert!(matches!(imported_parent, ProjectEntryRef::Folder { .. }));
    assert_eq!(
        snapshot
            .entries
            .iter()
            .find(|entry| entry.key == imported_parent)
            .unwrap()
            .parent,
        Some(destination.clone())
    );
    assert!(snapshot.entries.iter().any(|entry| {
        matches!(
            entry.kind,
            ProjectEntryKind::Asset {
                asset_kind: AssetKind::Model
            }
        ) && entry.parent == Some(imported_parent.clone())
    }));

    let initial = controller.save_project();
    assert!(complete_task(&mut controller, initial).error_code.is_none());
    assert!(controller.close_project().error_code.is_none());
    let initial = controller.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Folder3dImport.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(complete_task(&mut controller, initial).error_code.is_none());
    let reopened = controller
        .session
        .as_ref()
        .unwrap()
        .current_explorer_snapshot()
        .unwrap();
    assert_eq!(
        reopened
            .entries
            .iter()
            .find(|entry| entry.key == ProjectEntryRef::Asset { id: prefab })
            .unwrap()
            .parent,
        Some(imported_parent)
    );

    let revision = scene_revision(&controller);
    let invalid = controller.scene_import_source_into(
        crate::gltf_source::GltfSource::self_contained(scene_test_glb(), "triangle.glb".into()),
        Some(ProjectEntryRef::Folder {
            path: db::AssetPath::new("Missing").unwrap(),
        }),
    );
    assert!(invalid.error_code.is_some());
    assert_eq!(scene_revision(&controller), revision);
    assert!(
        controller
            .scene_import_target(&browser_entry("library", folder.entry_key))
            .is_err()
    );
}

fn open_ui_for_test(controller: &mut ProjectController, asset: AssetId) {
    let initial = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::OpenPreview {
            key: asset.to_string(),
        },
    );
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(controller.active_ui_asset(), Some(asset));
    assert!(controller.ui_snapshot().unwrap().document.is_some());
}

#[test]
fn ui_author_layout_uses_project_history_and_saved_asset_identity() {
    let (temporary, mut controller) = controller_fixture("UiAuthorHistory");
    let first: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let second: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    open_ui_for_test(&mut controller, first);
    let initial = controller.ui_create_widget("Button", None);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let doc = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
    let child = doc.nodes[&doc.root].children[0].child;
    assert!(controller.ui_select_node(child).error_code.is_none());
    let initial = controller.ui_set_property(
        "text",
        cell_semantics::SemanticValue::Text("Saved UI".into()),
    );
    drain_scene_tasks(&mut controller, initial);
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    drain_scene_tasks(&mut controller, initial);
    assert_ne!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&child]
            .text,
        "Saved UI"
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&child]
            .text,
        "Saved UI"
    );
    let initial = controller.ui_save();
    drain_scene_tasks(&mut controller, initial);
    assert!(!controller.ui_snapshot().unwrap().dirty);
    open_ui_for_test(&mut controller, second);
    assert!(controller.ui_select_node(child).error_code.is_some());
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .len(),
        1
    );
    assert!(controller.close_project().error_code.is_none());
    let path = temporary.path().join("UiAuthorHistory.cell");
    let initial = controller.open_project(ProjectSelection::NativePath(
        path.to_string_lossy().into_owned(),
    ));
    complete_task(&mut controller, initial);
    open_ui_for_test(&mut controller, first);
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&child]
            .text,
        "Saved UI"
    );
}

#[test]
fn ui_author_switch_cancels_unpublished_edit_and_rejects_busy_input() {
    let (_temporary, mut controller) = controller_fixture("UiAuthorCancel");
    let first: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let second: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    open_ui_for_test(&mut controller, first);
    let revision = scene_revision(&controller);
    #[cfg(feature = "memory-authoring-test")]
    let authority = session_fixture_authority(&controller);
    let gate = gate_next_project_worker(&mut controller);
    assert!(
        controller
            .ui_create_widget("Button", None)
            .error_code
            .is_none()
    );
    assert_eq!(
        controller.ui_create_widget("Button", None).error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    let changed = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::OpenPreview {
            key: second.to_string(),
        },
    );
    gate.wait();
    let outcomes = drain_scene_tasks(&mut controller, changed);
    #[cfg(feature = "memory-authoring-test")]
    {
        let cancelled = Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Cancelled,
        ));
        assert!(
            outcomes.iter().any(|result| result.error_code == cancelled),
            "{outcomes:?}"
        );
        assert!(
            outcomes
                .iter()
                .all(|result| { result.error_code.is_none() || result.error_code == cancelled }),
            "{outcomes:?}"
        );
        assert_session_fixture_unchanged(&controller, &authority);
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    assert!(
        outcomes.iter().all(|result| result.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(scene_revision(&controller), revision);
    assert_eq!(controller.active_ui_asset(), Some(second));
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .len(),
        1
    );
    open_ui_for_test(&mut controller, first);
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .len(),
        1
    );
}
#[test]
fn ui_author_structure_commands_preserve_identity_history_and_saved_tree() {
    let (temporary, mut controller) = controller_fixture("UiStructure");
    let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    open_ui_for_test(&mut controller, asset);
    let initial = controller.ui_create_widget("VBox", None);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let doc = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
    let root = doc.root;
    let group = doc.nodes[&root].children[0].child;
    let initial = controller.ui_create_widget("Label", Some(group));
    drain_scene_tasks(&mut controller, initial);
    let before = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    let leaf = before.nodes[&group].children[0].child;
    let initial = controller.ui_clone_node(group);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let cloned = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    let copy = cloned.nodes[&root].children[1].child;
    let copy_leaf = cloned.nodes[&copy].children[0].child;
    assert_ne!(copy, group);
    assert_ne!(copy_leaf, leaf);
    assert_eq!(cloned.layout(copy), before.layout(group));
    assert_eq!(cloned.layout(copy_leaf), before.layout(leaf));
    let initial = controller.ui_reorder_node(copy, 0);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&root]
            .children[0]
            .child,
        copy
    );
    let initial = controller.ui_reparent_node(leaf, copy, 1, false);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let expected = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    assert_eq!(expected.parent_of(leaf), Some(copy));
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .parent_of(leaf),
        Some(group)
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    drain_scene_tasks(&mut controller, initial);
    assert_eq!(
        controller.ui_snapshot().unwrap().document.as_ref().unwrap(),
        &expected
    );
    let initial = controller.ui_save();
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    assert!(controller.close_project().error_code.is_none());
    let initial = controller.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("UiStructure.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    complete_task(&mut controller, initial);
    open_ui_for_test(&mut controller, asset);
    assert_eq!(
        controller.ui_snapshot().unwrap().document.as_ref().unwrap(),
        &expected
    );
}

#[test]
fn ui_author_structure_rejects_invalid_targets_stale_readonly_and_busy_atomically() {
    let (temporary, mut controller) = controller_fixture("UiStructureRejected");
    let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let other = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    open_ui_for_test(&mut controller, other);
    let foreign = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    open_ui_for_test(&mut controller, asset);
    let initial = controller.ui_create_widget("VBox", None);
    drain_scene_tasks(&mut controller, initial);
    let doc = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    let root = doc.root;
    let group = doc.nodes[&root].children[0].child;
    let initial = controller.ui_create_widget("VBox", Some(group));
    drain_scene_tasks(&mut controller, initial);
    let doc = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    let descendant = doc.nodes[&group].children[0].child;
    for operation in 0..6 {
        let revision = scene_revision(&controller);
        let initial = match operation {
            0 => controller.ui_clone_node(root),
            1 => controller.ui_reorder_node(root, 0),
            2 => controller.ui_reparent_node(group, foreign, 0, true),
            3 => controller.ui_reparent_node(group, group, 0, true),
            4 => controller.ui_reparent_node(root, group, 0, true),
            _ => controller.ui_reparent_node(group, descendant, 0, true),
        };
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .any(|o| o.error_code.is_some())
        );
        let initial = controller.ui_refresh();
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(scene_revision(&controller), revision);
        assert_eq!(
            controller.ui_snapshot().unwrap().document.as_ref().unwrap(),
            &doc
        );
    }
    let initial = controller.ui_save();
    drain_scene_tasks(&mut controller, initial);
    let mut reader = ProjectController::new();
    let initial = reader
        .apply_startup(DesktopProjectStartup::parse(
            Some(
                temporary
                    .path()
                    .join("UiStructureRejected.cell")
                    .as_os_str(),
            ),
            Some(std::ffi::OsStr::new("read-only")),
        ))
        .unwrap();
    complete_task(&mut reader, initial);
    open_ui_for_test(&mut reader, asset);
    for initial in [
        reader.ui_clone_node(group),
        reader.ui_reorder_node(group, 0),
        reader.ui_reparent_node(group, root, 0, true),
    ] {
        assert_eq!(
            initial.error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::ReadOnly
            ))
        );
    }
    let gate = gate_next_project_worker(&mut controller);
    assert!(controller.ui_clone_node(group).error_code.is_none());
    for initial in [
        controller.ui_clone_node(group),
        controller.ui_reorder_node(group, 0),
        controller.ui_reparent_node(group, root, 0, true),
    ] {
        assert_eq!(
            initial.error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Busy
            ))
        );
    }
    gate.wait();
    drain_scene_tasks(&mut controller, outcome("wait"));
    // A stale author cursor must reject atomically even when Published is unchanged.
    let stale = controller.ui_snapshot().unwrap().clone();
    let initial = controller.ui_create_widget("Label", None);
    drain_scene_tasks(&mut controller, initial);
    let accepted = controller.ui_snapshot().unwrap().clone();
    #[cfg(feature = "memory-authoring-test")]
    let authority = session_fixture_authority(&controller);
    for operation in 0..3 {
        // Reinstall the stale lease for each attempt; a rejected receipt may
        // legitimately refresh the displayed snapshot before the next attempt.
        controller.ui_author.set_test_snapshot(stale.clone());
        let initial = match operation {
            0 => controller.ui_clone_node(group),
            1 => controller.ui_reorder_node(group, 0),
            _ => controller.ui_reparent_node(group, root, 0, true),
        };
        let outcomes = drain_scene_tasks(&mut controller, initial);
        let conflict = Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::RevisionConflict,
        ));
        assert!(
            outcomes.iter().any(|result| result.error_code == conflict),
            "{outcomes:?}"
        );
        assert!(
            outcomes
                .iter()
                .all(|result| { result.error_code.is_none() || result.error_code == conflict }),
            "{outcomes:?}"
        );
        #[cfg(feature = "memory-authoring-test")]
        assert_session_fixture_unchanged(&controller, &authority);
        let initial = controller.ui_refresh();
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|result| result.error_code.is_none()),
            "{outcomes:?}"
        );
        assert_eq!(
            controller.ui_snapshot().unwrap().document,
            accepted.document
        );
        assert_eq!(
            controller.ui_snapshot().unwrap().document_revision,
            accepted.document_revision
        );
        assert_eq!(
            controller.ui_snapshot().unwrap().project_revision,
            accepted.project_revision
        );
    }
}
#[test]
fn ui_author_clone_allocates_grid_cells_and_dock_regions_atomically() {
    use ui_editor::layout_document::StoredSlot;
    let (_temporary, mut controller) = controller_fixture("UiCloneSlots");
    let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    open_ui_for_test(&mut controller, asset);
    for tag in ["GridPanel", "UniformGridPanel", "DockPanel"] {
        let initial = controller.ui_create_widget(tag, None);
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        let doc = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
        let parent = doc.nodes[&doc.root].children.last().unwrap().child;
        let initial = controller.ui_create_widget("Label", Some(parent));
        drain_scene_tasks(&mut controller, initial);
        let source = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&parent]
            .children[0]
            .child;
        let count = if tag == "DockPanel" { 4 } else { 1 };
        for _ in 0..count {
            let initial = controller.ui_clone_node(source);
            assert!(
                drain_scene_tasks(&mut controller, initial)
                    .iter()
                    .all(|o| o.error_code.is_none())
            );
            let doc = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
            let copy = doc.nodes[&parent].children[1].child;
            match (doc.layout(source).unwrap(), doc.layout(copy).unwrap()) {
                (
                    StoredSlot::Grid {
                        row: a,
                        column: b,
                        item,
                        horizontal,
                        vertical,
                    },
                    StoredSlot::Grid {
                        row: c,
                        column: d,
                        item: item2,
                        horizontal: horizontal2,
                        vertical: vertical2,
                    },
                ) => {
                    assert_ne!((a, b), (c, d));
                    assert_eq!(
                        (item, horizontal, vertical),
                        (item2, horizontal2, vertical2)
                    );
                }
                (
                    StoredSlot::Dock {
                        region,
                        item,
                        horizontal,
                        vertical,
                        ..
                    },
                    StoredSlot::Dock {
                        region: region2,
                        item: item2,
                        horizontal: horizontal2,
                        vertical: vertical2,
                        ..
                    },
                ) => {
                    assert_ne!(region, region2);
                    assert_eq!(
                        (item, horizontal, vertical),
                        (item2, horizontal2, vertical2)
                    );
                }
                _ => panic!("unexpected clone placement"),
            }
        }
        if tag == "DockPanel" {
            let before = controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .clone();
            let revision = scene_revision(&controller);
            let initial = controller.ui_clone_node(source);
            assert!(
                drain_scene_tasks(&mut controller, initial)
                    .iter()
                    .any(|o| o.error_code.is_some())
            );
            let initial = controller.ui_refresh();
            drain_scene_tasks(&mut controller, initial);
            assert_eq!(scene_revision(&controller), revision);
            assert_eq!(
                controller.ui_snapshot().unwrap().document.as_ref().unwrap(),
                &before
            );
        }
    }
}

pub(crate) mod fixture_author_reads {
    use cell_project::*;
    use cell_storage::OperationContext;
    use std::collections::BTreeMap;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    // Count the real authorized reads, including failed or unpolled requests.
    // Every other capability delegates to the same Session authority.
    struct Probe {
        inner: ProjectSessionHandle,
        reads: Arc<Mutex<BTreeMap<db::AssetId, usize>>>,
        observations: Observations,
    }

    #[derive(Clone, Default)]
    pub(crate) struct Observations {
        reads: Arc<Mutex<BTreeMap<db::AssetId, usize>>>,
        images: Arc<Mutex<BTreeMap<db::AssetId, usize>>>,
        document_saves: Arc<AtomicUsize>,
        image_failure: Arc<Mutex<Option<ProjectSessionErrorCode>>>,
    }
    impl Observations {
        pub(crate) fn document_reads(&self, asset: db::AssetId) -> usize {
            count(&self.reads, asset)
        }
        pub(crate) fn image_requests(&self, asset: db::AssetId) -> usize {
            count(&self.images, asset)
        }
        pub(crate) fn document_saves(&self) -> usize {
            self.document_saves.load(Ordering::SeqCst)
        }
        pub(crate) fn fail_images(&self, error: Option<ProjectSessionErrorCode>) {
            *self.image_failure.lock().unwrap() = error;
        }
    }

    pub(crate) fn install_observed(controller: &mut super::ProjectController) -> Observations {
        let observations = Observations::default();
        controller.session = Some(Arc::new(Probe {
            inner: controller.session.as_ref().unwrap().clone(),
            reads: observations.reads.clone(),
            observations: observations.clone(),
        }));
        observations
    }

    pub(super) fn install(
        controller: &mut super::ProjectController,
    ) -> Arc<Mutex<BTreeMap<db::AssetId, usize>>> {
        let original = controller.session.as_ref().unwrap().clone();
        #[cfg(feature = "memory-authoring-test")]
        {
            let cursor = original.edit_cursor().unwrap();
            assert_eq!(cursor.seq, 0, "install before any author edit");
            assert!(
                original
                    .session_is_fully_published(original.manifest().project_id, cursor)
                    .unwrap()
            );
            assert!(
                controller
                    .session_recovery
                    .drain_observations_for_test()
                    .is_empty()
            );
            controller.session_recovery.retire(&original);
            assert!(!controller.session_recovery.owns_source_for_test(&original));
        }
        let reads = install_observed(controller).reads;
        #[cfg(feature = "memory-authoring-test")]
        assert_eq!(
            controller.activate_production_authoring().unwrap(),
            super::super::ProjectAuthoringMode::Session
        );
        reads
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn assert_single_recovery_source(controller: &super::ProjectController) {
        let session = controller.session.as_ref().unwrap();
        let cursor = session.edit_cursor().unwrap();
        let observed = controller.session_recovery.drain_observations_for_test();
        assert_eq!(
            observed.len(),
            1,
            "one observer transport for all edits: {observed:?}"
        );
        assert_eq!(observed[0].project, session.manifest().project_id);
        assert_eq!(observed[0].edit_session, cursor.session);
        assert_eq!(observed[0].latest_edit_seq, cursor.seq);
        assert!(controller.session_recovery.owns_source_for_test(session));
    }

    pub(super) fn count(reads: &Mutex<BTreeMap<db::AssetId, usize>>, asset: db::AssetId) -> usize {
        *reads.lock().unwrap().get(&asset).unwrap_or(&0)
    }

    macro_rules! forward {
        ($(
            $(#[$attribute:meta])*
            fn $name:ident $(<$generic:lifetime>)? (
                &$($borrow:lifetime)? self $(, $argument:ident: $type:ty)* $(,)?
            ) -> $result:ty;
        )*) => {
            $(
                $(#[$attribute])*
                fn $name $(<$generic>)? (
                    &$($borrow)? self $(, $argument: $type)*
                ) -> $result {
                    self.inner.$name($($argument),*)
                }
            )*
        };
    }

    impl ProjectSessionQueryPort for Probe {
        forward! {
            fn authorize_asset_views(&self, project: db::ProjectId, assets: &[db::AssetId], revision: ProjectRevision) -> Result<(), ProjectSessionPortError>;
            fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn session_edit_result_byte_page(&self, reference: &ProjectChangeSetRef, offset: usize, limit: usize, max_bytes: usize) -> Result<ProjectSessionResultBytePage, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn session_edit_change_page(&self, reference: &ProjectChangeSetRef, offset: usize, limit: usize, max_bytes: usize) -> Result<ProjectSessionChangePage, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn session_author_root_lease(&self, project: db::ProjectId, asset: db::AssetId, revision: ProjectRevision, cursor: ProjectEditCursor, max_bytes: u64) -> Result<ProjectAuthorRootLease, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn session_is_fully_published(&self, project: db::ProjectId, cursor: ProjectEditCursor) -> Result<bool, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn recovery_candidates(&self) -> ProjectSessionFuture<'_, Vec<cell_project::session_recovery::RecoveryCandidate>>;
            #[cfg(feature = "memory-authoring-test")]
            fn reconcile_session_recovery(&self, request: cell_project::session_recovery::RecoveryReconciliationRequest) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
            fn resource_package_companions(&self, assets: &[db::AssetId], revision: ProjectRevision) -> Result<Vec<db::AssetId>, ProjectSessionPortError>;
            fn read_saved_author_document(&self, request: ProjectSavedAuthorDocumentRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument>;
            fn saved_publication_snapshot(&self, project: db::ProjectId, expected: ProjectRevision) -> ProjectSessionFuture<'_, cell_project::ProjectSavedPublicationSnapshot>;
            fn read_saved_publication_blob(&self, request: ProjectResourceBlobRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectResourceBlob>;
            fn read_resource_blob(&self, request: ProjectResourceBlobRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectResourceBlob>;
            fn read_asset_metadata(&self, project: db::ProjectId, asset: db::AssetId, revision: ProjectRevision) -> ProjectSessionFuture<'_, AuthorizedAssetEntry>;
            fn query_assets(&self, request: ProjectAssetQuery) -> ProjectSessionFuture<'_, ProjectAssetPage>;
            fn query_domain(&self, request: ProjectDomainQuery) -> ProjectSessionFuture<'_, ProjectDomainView>;
            fn query_entrypoint(&self, query: ProjectEntrypointQuery) -> ProjectSessionFuture<'_, ProjectEntrypointView>;
            fn manifest(&self) -> &db::ProjectManifest;
            fn query_project_settings(&self, query: ProjectSettingsQuery) -> ProjectSessionFuture<'_, ProjectSettingsView>;
            fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError>;
            fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
            fn current_browser_snapshot(&self, location: Option<&ProjectEntryRef>) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
            fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError>;
            fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError>;
        }

        #[cfg(feature = "memory-authoring-test")]
        fn session_author_image(
            &self,
            project: db::ProjectId,
            asset: db::AssetId,
            revision: ProjectRevision,
            cursor: ProjectEditCursor,
            max_bytes: u64,
        ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
            *self
                .observations
                .images
                .lock()
                .unwrap()
                .entry(asset)
                .or_default() += 1;
            if let Some(code) = *self.observations.image_failure.lock().unwrap() {
                return Err(ProjectSessionPortError::new(
                    code,
                    "UI projection read gate",
                    "controlled author image failure",
                ));
            }
            self.inner
                .session_author_image(project, asset, revision, cursor, max_bytes)
        }

        fn read_author_document(
            &self,
            request: ProjectAuthorDocumentRequest,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
            let mut reads = self.reads.lock().unwrap();
            *reads.entry(request.asset).or_default() += 1;
            drop(reads);
            self.inner.read_author_document(request, context)
        }
    }

    impl ProjectSessionAdapterPort for Probe {
        forward! {
            fn configure_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
            fn register_entrypoint_policy(&self, policy: ProjectEntrypointPolicy) -> Result<(), ProjectSessionPortError>;
            fn register_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
            fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError>;
            fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError>;
        }
    }

    impl ProjectSessionCommandPort for Probe {
        #[cfg(feature = "memory-authoring-test")]
        fn save_document_session_edits(
            &self,
            id: ProjectCommandId,
            asset: db::AssetId,
            label: String,
            revision: ProjectRevision,
            cursor: ProjectEditCursor,
        ) -> ProjectSessionFuture<'_, ProjectSessionSaveResult> {
            self.observations
                .document_saves
                .fetch_add(1, Ordering::SeqCst);
            self.inner
                .save_document_session_edits(id, asset, label, revision, cursor)
        }
        forward! {
            fn execute_command_at_revision(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectCommandResult>;
            #[cfg(feature = "memory-authoring-test")]
            fn accept_session_edit_receipt(&self, id: ProjectCommandId, command: ProjectCommand, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditReceipt>;
            #[cfg(feature = "memory-authoring-test")]
            fn accept_session_edit(&self, id: ProjectCommandId, command: ProjectCommand, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
            #[cfg(feature = "memory-authoring-test")]
            fn accept_prepared_session_edit(&self, plan: ProjectPreparedCommand, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
            #[cfg(feature = "memory-authoring-test")]
            fn save_all_session_edits(&self, id: ProjectCommandId, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionSaveResult>;
            #[cfg(feature = "memory-authoring-test")]
            fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64>;
            #[cfg(feature = "memory-authoring-test")]
            fn restore_session_recovery(&self, paths: Vec<cell_storage::VirtualPath>) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
            fn begin_import(&self, budget: ImportBudget, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ImportRun>;
            fn stage_import_blob<'a>(&'a self, run: &'a ImportRun, bytes: &'a [u8], context: OperationContext) -> ProjectSessionFuture<'a, StagedBlob>;
            fn seal_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, SealedImport>;
            fn cancel_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, ()>;
            fn prepare_import_graph(&self, seal: SealedImport, graph: ImportCandidateGraph, destination: ProjectEntryRef, label: String, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
            fn prepare_command(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
            fn apply_prepared(&self, plan: ProjectPreparedCommand) -> ProjectSessionFuture<'_, ProjectCommandResult>;
            fn execute_command<'a>(&'a self, command: ProjectCommand, label: String) -> ProjectSessionFuture<'a, ProjectCommandResult>;
        }
    }

    impl ProjectSessionExternalPort for Probe {
        forward! {
            fn poll_external_changes(&self) -> Result<ProjectSessionExternalState, ProjectSessionPortError>;
            fn prepare_external_changes(&self) -> ProjectSessionFuture<'_, ExternalChangePlan>;
            fn apply_external_changes(&self, plan: ExternalChangePlan, resolutions: BTreeMap<String, ExternalChangeResolution>) -> ProjectSessionFuture<'_, ProjectCommandResult>;
            fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()>;
        }
    }
}

/// Install the fixture's real store before any Session identity is activated.
/// Wrapping create/open results here avoids retiring a second handle to one Core.
pub(crate) fn install_store_provider_for_ui_test(
    controller: &mut ProjectController,
    provider: cell_project::ProjectStoreProviderHandle,
) {
    assert!(
        controller.session.is_none(),
        "install before first create/open"
    );
    assert!(!controller.has_pending_operation() && !controller.has_pending_publication());
    controller.provider = Some(provider);
}

/// Test-only transport instrumentation over the same real session and manifest.
/// Does not open a second session or change the Project author/history authority.
pub(crate) fn install_query_transport_for_ui_test(
    controller: &mut ProjectController,
    transport: ProjectSessionHandle,
) {
    assert_eq!(
        controller.current_project_id(),
        Some(transport.manifest().project_id)
    );
    controller.session = Some(transport);
}

mod recent_projects_tests;
mod run_release_export_tests;
