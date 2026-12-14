//! Split Native open into a bounded view of a published document and the ordinary
//! author Session. Only the latter can be installed in the controller's Session slot.
use super::*;
use cell_project::{ProjectDocumentSnapshot, ProjectDocumentSource, ProjectSessionQueryPort};
use document_project::SelectedDocumentPort;

pub(crate) enum SavedOpenDocument {
    Ui(Arc<ui_editor::layout_document::LayoutDocument>),
    Blueprint(Arc<blueprint_editor::BlueprintEditor>),
    Scene(Arc<scene_editor::SceneResourceSnapshot>),
}

impl SavedOpenDocument {
    async fn decode(
        documents: &cell_project::ProjectDocumentProjectHandle,
        source: &ProjectDocumentSnapshot,
        selected_at: std::time::Instant,
    ) -> Result<Self, ProjectTaskFailure> {
        let unsupported = || {
            ProjectTaskFailure::Session(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "open selected document",
                "主入口没有可用的文档编辑器",
            ))
        };
        match &source.asset.kind {
            db::AssetKind::Custom(kind) if kind == "ui" => document_project::ui_layout(source)
                .map(|layout| Self::Ui(Arc::new(layout)))
                .map_err(ProjectTaskFailure::Session),
            db::AssetKind::Blueprint => blueprint_editor::BlueprintProjectAdapter::new()
                .decode_graph(&source.working.encode(), None)
                .map(|(_, graph)| Self::Blueprint(Arc::new(graph)))
                .map_err(|error| {
                    ProjectTaskFailure::Session(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::InvalidTarget,
                        "open saved Blueprint",
                        error.to_string(),
                    ))
                }),
            db::AssetKind::Scene | db::AssetKind::Prefab => {
                let scene = if source.working.referenced_assets().is_empty() {
                    document_project::standalone_scene_projection(
                        source,
                        cell_3d::display::ResourceDemand::FULL,
                        true,
                        &|| false,
                    )
                } else {
                    // Disposable read port only. A Saved snapshot must never become
                    // the controller's editable document or seed an author root.
                    let port =
                        SelectedDocumentPort::mount(documents.clone(), None, None, selected_at)
                            .map_err(ProjectTaskFailure::Session)?;
                    let version = cell_3d::projection::ResourceVersion {
                        asset: source.asset.id,
                        revision: source.asset.current_revision.ok_or_else(unsupported)?,
                    };
                    document_project::saved_scene_projection(
                        &port,
                        version,
                        source.asset.kind.clone(),
                        scene_editor::SceneSnapshotRequest {
                            project: source.baseline.project(),
                            revision: documents
                                .current_revision()
                                .map_err(ProjectTaskFailure::Session)?,
                            limits: SceneSnapshotLimits {
                                projection: document_project::preview_projection_limits(),
                                max_resource_bytes: 96 * 1024 * 1024,
                                ..Default::default()
                            },
                            context: OperationContext::default().with_budget(128 * 1024 * 1024),
                        },
                        None,
                    )
                    .await
                };
                scene
                    .map(|scene| Self::Scene(Arc::new(scene)))
                    .map_err(ProjectTaskFailure::Session)
            }
            _ => Err(unsupported()),
        }
    }
}

pub(crate) struct SavedOpenPreview {
    pub(crate) generation: u64,
    pub(crate) project: ProjectId,
    pub(crate) asset: AssetId,
    pub(crate) path: String,
    pub(crate) revision: u64,
    pub(crate) document: SavedOpenDocument,
    pub(super) presented_signal: Option<std::sync::mpsc::SyncSender<()>>,
    pub(crate) selected_at: std::time::Instant,
    pub(super) proof: SavedOpenProof,
    presented: bool,
}

pub(crate) struct DocumentOpenFrame {
    pub(crate) project: ProjectId,
    pub(crate) asset: AssetId,
    pub(crate) revision: u64,
    pub(crate) selected_at: std::time::Instant,
    generation: u64,
    path: String,
}

pub(super) struct SavedOpenProof {
    source: std::sync::Weak<dyn cell_project::ProjectDocumentSessionPort + Send + Sync>,
    baseline: cell_project::ProjectDocumentBaseline,
    resources: Vec<AssetId>,
}

impl SavedOpenProof {
    pub(super) fn valid(&self) -> bool {
        self.source.upgrade().is_some_and(|source| {
            pollster::block_on(source.recheck_saved_document(self.baseline)).is_ok()
                && self
                    .resources
                    .iter()
                    .all(|asset| source.authorize_asset_view(*asset).is_ok())
        })
    }
}

pub(super) struct NativeOpen {
    provider: ProjectStoreProviderHandle,
    locator: ProjectLocator,
    access: ProjectAccessMode,
    label: String,
    document_source: Option<cell_project::ProjectDocumentProjectHandle>,
    interactive: bool,
}

impl NativeOpen {
    pub(super) fn new(
        provider: ProjectStoreProviderHandle,
        path: &std::path::Path,
        access: ProjectAccessMode,
        label: &str,
    ) -> Self {
        Self {
            provider,
            locator: ProjectLocator::DesktopPath(path.to_owned()),
            access,
            label: label.to_owned(),
            document_source: None,
            interactive: false,
        }
    }

    pub(super) fn with_interactive_feedback(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    pub(super) async fn start(
        mut self,
        generation: u64,
        selected_at: std::time::Instant,
    ) -> ProjectTaskEvent {
        let source = match self.open_document_source().await {
            Ok(source) => source,
            Err(error) => return project_open_finished(failed_open(error), self.interactive),
        };
        if source.state().is_ok_and(|state| !state.dirty) {
            self.document_source = Some(source);
            let interactive = self.interactive;
            let event = self.open_clean_document(generation, selected_at).await;
            return project_open_finished(event, interactive);
        }
        let preview = Self::document_preview(&source, generation, selected_at).await;
        self.document_source = Some(source);
        if let Ok(preview) = preview {
            return ProjectTaskEvent::SavedPreviewAvailable {
                preview: Box::new(preview),
                open: self,
            };
        }
        self.restore(selected_at).await
    }

    /// A path supplied by the authorized lifecycle request has no picker
    /// presentation stage. It uses the same verified author opener.
    pub(super) async fn open_author_for_lifecycle(
        &mut self,
    ) -> Result<ProjectTaskEvent, ProjectTaskFailure> {
        let selected_at = std::time::Instant::now();
        self.document_source = Some(self.open_document_source().await?);
        let (session, author) = self.restore_document(selected_at).await?;
        Ok(ProjectTaskEvent::NativeOpenFinished {
            main: author.map(|snapshot| snapshot.asset.id),
            event: Box::new(self.opened_event(session).await),
        })
    }

    async fn open_clean_document(
        mut self,
        generation: u64,
        selected_at: std::time::Instant,
    ) -> ProjectTaskEvent {
        let (session, author) = match self.restore_document(selected_at).await {
            Ok(opened) => opened,
            Err(error) => return failed_open(error),
        };
        let main = author.as_ref().map(|snapshot| snapshot.asset.id);
        if let Some(author) = author.as_ref()
            && author.asset.kind == AssetKind::Custom("ui".into())
            && !author.dirty
        {
            let layout = match document_project::ui_layout(author) {
                Ok(layout) => layout,
                Err(error) => return failed_open(ProjectTaskFailure::Session(error)),
            };
            let baseline = author.baseline;
            let presentation = DocumentOpenFrame {
                project: baseline.project(),
                asset: author.asset.id,
                revision: baseline.document_revision(),
                path: author.asset.path.as_str().to_owned(),
                generation,
                selected_at,
            };
            return ProjectTaskEvent::CleanDocumentOpened {
                event: Box::new(self.opened_event(session).await),
                baseline,
                layout: Box::new(layout),
                presentation,
            };
        }
        ProjectTaskEvent::NativeOpenFinished {
            main,
            event: Box::new(self.opened_event(session).await),
        }
    }

    async fn document_preview(
        source: &cell_project::ProjectDocumentProjectHandle,
        generation: u64,
        selected_at: std::time::Instant,
    ) -> Result<SavedOpenPreview, ProjectTaskFailure> {
        let main = document_project::main_asset(source.as_ref(), ProjectDocumentSource::Saved)
            .map_err(ProjectTaskFailure::Session)?
            .ok_or_else(|| {
                ProjectTaskFailure::Session(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::NotFound,
                    "open saved entrypoint",
                    "项目没有已保存主入口",
                ))
            })?;
        let saved = source
            .open_saved_document(main)
            .await
            .map_err(ProjectTaskFailure::Session)?;
        trace_stage(selected_at, "source_read");
        let document = SavedOpenDocument::decode(source, &saved, selected_at).await?;
        let resources = match &document {
            SavedOpenDocument::Scene(scene) => scene
                .resource_provenances()
                .into_iter()
                .flat_map(|origins| origins.keys().map(|version| version.asset))
                .collect(),
            _ => Vec::new(),
        };
        trace_stage(selected_at, "domain_decoded");
        Ok(SavedOpenPreview {
            generation,
            project: saved.baseline.project(),
            asset: main,
            path: saved.asset.path.as_str().to_owned(),
            revision: saved.baseline.document_revision(),
            document,
            presented_signal: None,
            proof: SavedOpenProof {
                source: Arc::downgrade(source),
                baseline: saved.baseline,
                resources,
            },
            selected_at,
            presented: false,
        })
    }

    pub(super) async fn restore(mut self, selected_at: std::time::Instant) -> ProjectTaskEvent {
        let event = match self.restore_document(selected_at).await {
            Ok((session, author)) => ProjectTaskEvent::NativeOpenFinished {
                main: author.map(|snapshot| snapshot.asset.id),
                event: Box::new(self.opened_event(session).await),
            },
            Err(error) => failed_open(error),
        };
        project_open_finished(event, self.interactive)
    }

    async fn opened_event(&self, session: SelectedDocumentPort) -> ProjectTaskEvent {
        let browser_state = read_browser_state(&self.provider, session.manifest().project_id).await;
        document_opened_event(&self.label, session, browser_state)
    }

    async fn restore_document(
        &mut self,
        selected_at: std::time::Instant,
    ) -> Result<(SelectedDocumentPort, Option<ProjectDocumentSnapshot>), ProjectTaskFailure> {
        let ProjectLocator::DesktopPath(path) = &self.locator else {
            return Err(ProjectTaskFailure::Internal("需要本地文档工程路径".into()));
        };
        let source = self
            .document_source
            .take()
            .expect("selected document source");
        let project = source.manifest().project_id;
        let opened = Self::open_selected_document(source, path, selected_at).await;
        if matches!(&opened, Err(ProjectTaskFailure::Session(error)) if error.code() == ProjectSessionErrorCode::RevisionConflict)
        {
            // Only immutable opening is retried. Drop the old source and its
            // lease before retrying the same selected locator on a new read generation.
            let source = self.open_document_source().await?;
            if source.manifest().project_id != project {
                return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidTarget,
                    "open selected document",
                    "所选路径中的工程身份已变化",
                )));
            }
            return Self::open_selected_document(source, path, selected_at).await;
        }
        opened
    }

    async fn open_document_source(
        &self,
    ) -> Result<cell_project::ProjectDocumentProjectHandle, ProjectTaskFailure> {
        self.provider
            .open_document_project(self.locator.clone(), self.access)
            .await
            .map_err(ProjectTaskFailure::Store)
    }

    async fn open_selected_document(
        source: cell_project::ProjectDocumentProjectHandle,
        path: &std::path::Path,
        selected_at: std::time::Instant,
    ) -> Result<(SelectedDocumentPort, Option<ProjectDocumentSnapshot>), ProjectTaskFailure> {
        let author = document_project::open_author_main(source.as_ref())
            .await
            .map_err(ProjectTaskFailure::Session)?;
        let session = SelectedDocumentPort::mount(
            source,
            author.as_ref(),
            Some(path.to_owned()),
            selected_at,
        )
        .map_err(ProjectTaskFailure::Session)?;
        trace_stage(selected_at, "document_author_verified");
        Ok((session, author))
    }
}

pub(super) fn document_opened_event(
    label: &str,
    source: SelectedDocumentPort,
    browser_state: Option<ProjectBrowserViewState>,
) -> ProjectTaskEvent {
    let label = format!("{label} · {}", source.manifest().name);
    document_project::into_open_event(source, None, |session| ProjectTaskEvent::ProjectOpened {
        label,
        session,
        projects: Vec::new(),
        browser_state,
        scene_tool_state: None,
        scene_tool_warning: None,
    })
}

fn failed_open(error: ProjectTaskFailure) -> ProjectTaskEvent {
    if std::env::var_os("CELL_SAVED_PREVIEW_TRACE").is_some() {
        match &error {
            ProjectTaskFailure::Store(error) => {
                eprintln!("SAVED_PREVIEW_OPEN_FAILED code={:?}", error.code());
            }
            ProjectTaskFailure::Session(error) => {
                eprintln!("SAVED_PREVIEW_OPEN_FAILED code={:?}", error.code());
            }
            ProjectTaskFailure::Internal(error) => {
                eprintln!("SAVED_PREVIEW_OPEN_FAILED reason={error}");
            }
        }
    }
    ProjectTaskEvent::NativeOpenFinished {
        main: None,
        event: Box::new(ProjectTaskEvent::Failed(error)),
    }
}

pub(super) fn trace_stage(selected_at: std::time::Instant, stage: &str) {
    if std::env::var_os("CELL_SAVED_PREVIEW_TRACE").is_some() {
        eprintln!(
            "SAVED_PREVIEW_STAGE stage={stage} elapsed_us={}",
            selected_at.elapsed().as_micros()
        );
    }
}

impl ProjectController {
    pub(crate) fn clean_document_open_frame(&self) -> Option<&DocumentOpenFrame> {
        self.document_open_frame.as_ref().filter(|frame| {
            frame.generation == self.open_preview_generation
                && self.active_document() == Some((frame.asset, EditorKind::Ui))
                && self.current_project_id() == Some(frame.project)
        })
    }

    pub(crate) fn mark_clean_document_presented(&mut self) {
        if let Some(frame) = self.document_open_frame.take()
            && std::env::var_os("CELL_SAVED_PREVIEW_TRACE").is_some()
        {
            eprintln!(
                "SAVED_PREVIEW_PRESENTED generation={} project={} asset={} path={:?} revision={} elapsed_us={} surface=author",
                frame.generation,
                frame.project,
                frame.asset,
                frame.path,
                frame.revision,
                frame.selected_at.elapsed().as_micros(),
            );
        }
    }

    pub(crate) fn saved_open_preview(&self) -> Option<&SavedOpenPreview> {
        self.saved_preview.as_ref()
    }

    /// Called by the desktop host after presenting a frame containing this view.
    pub(crate) fn mark_saved_preview_presented(&mut self, generation: u64) {
        if let Some(preview) = self.saved_preview.as_mut()
            && preview.generation == generation
            && !preview.presented
        {
            preview.presented = true;
            if let Some(signal) = preview.presented_signal.take() {
                let _ = signal.try_send(());
            }
            if std::env::var_os("CELL_SAVED_PREVIEW_TRACE").is_some() {
                eprintln!(
                    "SAVED_PREVIEW_PRESENTED generation={} project={} asset={} path={:?} revision={} elapsed_us={}",
                    generation,
                    preview.project,
                    preview.asset,
                    preview.path,
                    preview.revision,
                    preview.selected_at.elapsed().as_micros()
                );
            }
        }
    }
}

#[cfg(all(test, feature = "memory-authoring-test"))]
mod mixed_effect_tests;

#[cfg(all(test, feature = "memory-authoring-test"))]
mod document_open_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        ProjectDocumentInitialState, ProjectLifecycleCommands, ProjectStoreProvider,
    };
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    use db::{AssetImport, AssetPath};
    use ui_editor::{
        UiProjectAdapter,
        layout_document::{LayoutDocument, UiLayoutNode},
    };

    #[test]
    fn document_workbench_directory_opens_requested_bodies_and_releases_main() {
        use blueprint_editor::BlueprintProjectAdapter;
        use cell_3d::document::SceneComponentKind;
        use cell_project::{ProjectDomainAdapter, ProjectDomainPreparationBudget};
        use db::AssetId;
        use scene_editor::SceneProjectAdapter;

        struct FixtureBudget;
        impl ProjectDomainPreparationBudget for FixtureBudget {
            fn reserve(
                &mut self,
                _: u64,
                _: u64,
                _: u64,
            ) -> Result<(), cell_project::ProjectCommandError> {
                Ok(())
            }
        }

        let fixture = std::env::var_os("CELL_DOCUMENT_TABS_FIXTURE").map(std::path::PathBuf::from);
        let temp = fixture.is_none().then(|| tempfile::tempdir().unwrap());
        let root = fixture
            .as_deref()
            .unwrap_or_else(|| temp.as_ref().unwrap().path());
        let path = root.join("DocumentTabs.cell");
        let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
            root.join("state"),
        ));
        let ui = Arc::new(UiProjectAdapter::new());
        let blueprint = Arc::new(BlueprintProjectAdapter::new());
        let scene = Arc::new(SceneProjectAdapter::new());
        blueprint.prepare_environment(&mut FixtureBudget).unwrap();
        provider
            .register_domain_adapters(vec![ui.clone(), blueprint.clone(), scene.clone()])
            .unwrap();
        let a: AssetId = SystemIdGenerator.generate();
        let b: AssetId = SystemIdGenerator.generate();
        let program: AssetId = SystemIdGenerator.generate();
        let spatial: AssetId = SystemIdGenerator.generate();
        let a_layout = LayoutDocument::new("A", UiLayoutNode::new("Label"));
        let b_layout = LayoutDocument::new("B", UiLayoutNode::new("Label"));
        let mut scene_document = cell_3d::document::SceneDocument::new("Scene");
        let entity = scene_document
            .create_entity(&mut SystemIdGenerator, None, "Cube")
            .unwrap();
        scene_document
            .add_component(
                &mut SystemIdGenerator,
                entity,
                SceneComponentKind::CubeMesh(Default::default()),
            )
            .unwrap();
        let program_bytes = blueprint.create_document(program).unwrap();
        let graph = blueprint.decode_graph(&program_bytes, None).unwrap().0;
        let imported = [
            (
                a,
                "A.eui",
                AssetKind::Custom("ui".into()),
                ui.encode_layout(&a_layout).unwrap(),
            ),
            (
                b,
                "B.eui",
                AssetKind::Custom("ui".into()),
                ui.encode_layout(&b_layout).unwrap(),
            ),
            (
                program,
                "Graph.blueprint",
                AssetKind::Blueprint,
                program_bytes,
            ),
            (
                spatial,
                "Scene.scene",
                AssetKind::Scene,
                scene.encode(&scene_document).unwrap(),
            ),
        ];
        let initial = pollster::block_on(
            ProjectLifecycleCommands::trusted_local(provider.as_ref()).create_document_project(
                ProjectCreateRequest {
                    name: "Document Tabs".into(),
                    locator: Some(ProjectLocator::DesktopPath(path.clone())),
                },
                ProjectDocumentInitialState {
                    main: Some(a),
                    assets: imported
                        .into_iter()
                        .map(|(id, path, kind, bytes)| AssetImport {
                            id,
                            kind,
                            path: AssetPath::new(path).unwrap(),
                            display_name: path.into(),
                            tags: Default::default(),
                            message: "Native tabs fixture".into(),
                            bytes,
                        })
                        .collect(),
                },
            ),
        )
        .unwrap();
        let project = initial.manifest().project_id;
        drop(initial);
        if fixture.is_some() {
            let metadata = serde_json::json!({
                "project": project,
                "a": a,
                "b": b,
                "a_target": ui_editor::widget_ref(a, a_layout.root),
                "b_target": ui_editor::widget_ref(b, b_layout.root),
                "blueprint": program,
                "blueprint_graph": blueprint_editor::graph_semantic_ref(program.into_raw(), graph),
                "scene": spatial,
                "scene_target": scene_editor::entity_ref(spatial, entity),
            });
            std::fs::write(
                root.join("fixture.json"),
                serde_json::to_vec_pretty(&metadata).unwrap(),
            )
            .unwrap();
        }

        let mut controller = ProjectController::new();
        controller.open_preview_generation = 1;
        let open = NativeOpen::new(provider, &path, ProjectAccessMode::Writable, "Open");
        let event = pollster::block_on(open.start(1, std::time::Instant::now()));
        let result = controller.apply_task_event(event);
        assert!(result.error_code.is_none(), "{}", result.status);
        assert_eq!(controller.active_document(), Some((a, EditorKind::Ui)));
        let session = controller.session.as_ref().unwrap().clone();
        let documents = session.document_session().unwrap();
        assert!(documents.current_open_document(b).is_err());
        assert!(documents.current_open_document(program).is_err());
        assert!(documents.current_open_document(spatial).is_err());
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while controller.document_directory.needs_poll() {
            assert!(
                std::time::Instant::now() < deadline,
                "authorized directory did not finish"
            );
            if let Some(result) = controller.poll_document_directory() {
                assert!(result.error_code.is_none(), "{}", result.status);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(controller.document_catalog().unwrap().len(), 4);
        assert!(documents.current_open_document(spatial).is_err());

        let opened = controller.open_document(project, b);
        assert!(opened.error_code.is_none(), "{}", opened.status);
        while controller.active_document() != Some((b, EditorKind::Ui)) {
            assert!(
                std::time::Instant::now() < deadline,
                "the selected B tab did not open"
            );
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{}", result.status);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let original = documents.current_open_document(a).unwrap();
        documents
            .try_close_document_view(original.baseline)
            .unwrap();
        controller.close_document(a);
        assert!(documents.current_open_document(a).is_err());
        assert!(documents.current_open_document(program).is_err());
        assert!(documents.current_open_document(spatial).is_err());
    }

    #[test]
    fn document_project_prepared_save_does_not_require_open_views() {
        use cell_project::{
            ProjectDocumentCommandAcknowledgement, ProjectDocumentCommandOutcome,
            ProjectDocumentSource, ProjectEntryRef, ProjectSessionCommandPort,
            ProjectSessionErrorCode,
        };

        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("Reviewed.cell");
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            let ui = Arc::new(UiProjectAdapter::new());
            provider.register_domain_adapters(vec![ui]).unwrap();
            let documents = ProjectLifecycleCommands::trusted_local(&provider)
                .create_empty_document_project(ProjectCreateRequest {
                    name: "Reviewed save".into(),
                    locator: Some(ProjectLocator::DesktopPath(path.clone())),
                })
                .await
                .unwrap();
            let port = SelectedDocumentPort::mount(
                documents.clone(),
                None,
                Some(path),
                std::time::Instant::now(),
            )
            .unwrap();
            let initial = documents.current_revision().unwrap();
            let stale_empty = port
                .prepare_command(ProjectCommand::SaveAll, "Empty save".into(), initial)
                .await
                .unwrap();
            assert!(stale_empty.preview().changes.is_empty());

            let create = port
                .prepare_command(
                    ProjectCommand::CreateAsset {
                        parent: ProjectEntryRef::Project {
                            id: documents.manifest().project_id,
                        },
                        name: "Unopened.eui".into(),
                        kind: AssetKind::Custom("ui".into()),
                    },
                    "Create unopened document".into(),
                    initial,
                )
                .await
                .unwrap();
            assert_eq!(documents.current_revision().unwrap(), initial);
            let create_id = create.preview().command_id;
            let accepted = port.apply_prepared(create).await.unwrap();
            assert_eq!(accepted.command_id, create_id);
            assert_eq!(accepted.status, ProjectCommandStatus::AcceptedInSession);
            documents.flush_document_recovery().await.unwrap();
            assert_eq!(
                port.apply_prepared(stale_empty).await.unwrap_err().code(),
                ProjectSessionErrorCode::RevisionConflict
            );
            let asset = documents
                .list_project_documents(ProjectDocumentSource::Author, None, 1)
                .await
                .unwrap()
                .assets[0]
                .id;
            assert!(documents.current_open_document(asset).is_err());
            let save = port
                .prepare_command(
                    ProjectCommand::SaveAll,
                    "Reviewed SaveAll".into(),
                    accepted.revision,
                )
                .await
                .unwrap();
            assert_eq!(save.preview().expected_revision, accepted.revision);
            assert!(save.preview().affected_assets.contains(&asset));
            assert!(
                save.authorization_requirements()
                    .unwrap()
                    .iter()
                    .any(|requirement| requirement.capability.as_str() == "project.domain.commit")
            );
            let save_id = save.preview().command_id;
            let ticket = save.document_project_result_ticket().unwrap();
            assert_eq!(ticket.command_id, save_id);
            assert_eq!(documents.state().unwrap().saved_through, initial.value());
            let saved = port.apply_prepared(save).await.unwrap();
            assert_eq!(saved.status, ProjectCommandStatus::Applied);
            assert_eq!(saved.command_id, save_id);
            assert_eq!(saved.diff.from_revision, accepted.revision);
            assert_eq!(
                documents.state().unwrap().saved_through,
                saved.revision.value()
            );
            assert!(documents.current_open_document(asset).is_err());
            assert_eq!(
                documents
                    .query_command_result(ticket.clone())
                    .await
                    .unwrap(),
                ProjectDocumentCommandOutcome::Synced {
                    result: saved.clone()
                }
            );
            assert_eq!(
                documents
                    .acknowledge_observed_command_result(saved)
                    .await
                    .unwrap(),
                ProjectDocumentCommandAcknowledgement::Acknowledged
            );
            assert_eq!(
                documents.query_command_result(ticket).await.unwrap(),
                ProjectDocumentCommandOutcome::Expired
            );
        });
    }

    #[test]
    fn document_open_clean_handoff_patches_local_properties_and_slot_history() {
        use ui_editor::{
            author_commands::UiAuthorCommandPlan,
            layout_document::{ChildLink, StoredAnchorAxis, StoredSlot},
        };
        let temp = std::env::var_os("CELL_DOCUMENT_TEST_ROOT")
            .map_or_else(tempfile::tempdir, tempfile::tempdir_in)
            .unwrap();
        let path = temp.path().join("Open.cell");
        let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
            temp.path().join("state"),
        ));
        let adapter = Arc::new(UiProjectAdapter::new());
        provider
            .register_domain_adapters(vec![adapter.clone()])
            .unwrap();
        let mut layout = LayoutDocument::new("Main", UiLayoutNode::new("AnchorPanel"));
        let node = UiLayoutNode::new("Label");
        let label = node.id;
        let parent = layout.root;
        let initial_slot = StoredSlot::Anchor {
            x: StoredAnchorAxis::default(),
            y: StoredAnchorAxis::default(),
            pivot: [0., 0.],
            item: Default::default(),
        };
        layout
            .nodes
            .get_mut(&parent)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: label,
                slot: initial_slot,
            });
        layout.nodes.insert(label, node);
        let asset = SystemIdGenerator.generate();
        let initial = pollster::block_on(
            ProjectLifecycleCommands::trusted_local(provider.as_ref()).create_document_project(
                ProjectCreateRequest {
                    name: "Open".into(),
                    locator: Some(ProjectLocator::DesktopPath(path.clone())),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Custom("ui".into()),
                        path: AssetPath::new("Main.eui").unwrap(),
                        display_name: "Main".into(),
                        tags: Default::default(),
                        message: "Open fixture".into(),
                        bytes: adapter.encode_layout(&layout).unwrap(),
                    }],
                },
            ),
        )
        .unwrap();
        let project = initial.manifest().project_id;
        drop(initial);
        let open = NativeOpen::new(provider, &path, ProjectAccessMode::Writable, "Open");
        let selected_at = std::time::Instant::now();
        let event = pollster::block_on(open.start(1, selected_at));
        assert!(matches!(
            &event,
            ProjectTaskEvent::CleanDocumentOpened { .. }
        ));
        let mut controller = ProjectController::new();
        controller.open_preview_generation = 1;
        let outcome = controller.apply_task_event(event);
        assert!(outcome.error_code.is_none(), "{}", outcome.status);
        assert!(controller.saved_open_preview().is_none());
        assert!(controller.has_project_write_access());
        assert!(!controller.has_pending_operation());
        assert_eq!(controller.active_document(), Some((asset, EditorKind::Ui)));
        let frame = controller.clean_document_open_frame().unwrap();
        assert_eq!(
            (frame.project, frame.asset, frame.selected_at),
            (project, asset, selected_at)
        );
        let ui = controller.ui_snapshot().unwrap();
        let before = ui.document_revision;
        let before_project = ui.project_revision;
        let source = controller.session.as_ref().unwrap().clone();
        let request = ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: ui_editor::widget_ref(asset, label),
                operation: "ui.property_set".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "ui.property_name".parse().unwrap(),
                        SemanticValue::Text("text".into()),
                    ),
                    (
                        "ui.property_value".parse().unwrap(),
                        SemanticValue::Text("First edit".into()),
                    ),
                ]),
                expected_revision: Some(before),
                dry_run: false,
            },
        };
        let plan = pollster::block_on(source.prepare_command(
            request,
            "First edit".into(),
            before_project,
        ))
        .unwrap();
        let result = pollster::block_on(source.apply_prepared(plan)).unwrap();
        assert_eq!(result.status, ProjectCommandStatus::AcceptedInSession);
        assert!(controller.try_apply_document_ui_result(&result));
        let receipt = controller
            .ui_property_receipt()
            .expect("local property patch");
        assert_eq!(receipt.nodes.len(), 1);
        assert_eq!(receipt.nodes[0].after.text, "First edit");
        assert_eq!(
            controller.ui_snapshot().unwrap().document_revision,
            before + 1
        );
        controller.ui_select_node(label);
        let moved_slot = ui_editor::slot_inspector::parse_slot_field(
            initial_slot,
            "anchor.x.point.offset",
            "17",
        )
        .unwrap();
        let slot_plan =
            UiAuthorCommandPlan::layout_set(Some(asset), vec![(label, moved_slot)]).unwrap();
        let command = ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: ui_editor::widget_ref(asset, slot_plan.target),
                operation: slot_plan.operation.parse().unwrap(),
                arguments: slot_plan.arguments,
                expected_revision: Some(before + 1),
                dry_run: false,
            },
        };
        let documents = source.document_session().unwrap();
        pollster::block_on(documents.flush_document_recovery()).unwrap();
        let baseline = documents.current_open_document(asset).unwrap().baseline;
        let moved = pollster::block_on(documents.execute_document_command(baseline, command))
            .unwrap()
            .result;
        assert_eq!(moved.status, ProjectCommandStatus::AcceptedInSession);
        assert!(controller.try_apply_document_ui_result(&moved));
        let receipt = controller
            .ui_property_receipt()
            .expect("local Slot receipt");
        let [patch] = receipt.nodes.as_slice() else {
            panic!("one parent row");
        };
        assert_eq!(patch.after.id, parent);
        assert_eq!(patch.before.children[0].slot, initial_slot);
        assert_eq!(patch.after.children[0].slot, moved_slot);
        assert_eq!(controller.ui_selected_node(), Some(label));

        pollster::block_on(documents.flush_document_recovery()).unwrap();
        let baseline = documents.current_open_document(asset).unwrap().baseline;
        let undone =
            pollster::block_on(documents.execute_document_command(baseline, ProjectCommand::Undo))
                .unwrap()
                .result;
        assert_eq!(undone.status, ProjectCommandStatus::AcceptedInSession);
        assert!(controller.try_apply_document_ui_result(&undone));
        let receipt = controller
            .ui_property_receipt()
            .expect("local Undo Slot receipt");
        assert_eq!(receipt.nodes[0].before.children[0].slot, moved_slot);
        assert_eq!(receipt.nodes[0].after.children[0].slot, initial_slot);
        assert_eq!(controller.ui_selected_node(), Some(label));
        pollster::block_on(documents.flush_document_recovery()).unwrap();
    }
}
