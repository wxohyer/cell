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
        self.open_preview.document_open_frame.as_ref().filter(|frame| {
            frame.generation == self.open_preview.open_preview_generation
                && self.active_document() == Some((frame.asset, EditorKind::Ui))
                && self.current_project_id() == Some(frame.project)
        })
    }

    pub(crate) fn mark_clean_document_presented(&mut self) {
        if let Some(frame) = self.open_preview.document_open_frame.take()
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
        self.open_preview.saved_preview.as_ref()
    }

    /// Called by the desktop host after presenting a frame containing this view.
    pub(crate) fn mark_saved_preview_presented(&mut self, generation: u64) {
        if let Some(preview) = self.open_preview.saved_preview.as_mut()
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

