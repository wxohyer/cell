//! Split Native open into a bounded view of a published document and the ordinary
//! author Session. Only the latter can be installed in the controller's Session slot.
use super::*;

pub(crate) enum SavedOpenDocument {
    Ui(Arc<ui_editor::layout_document::LayoutDocument>),
    Blueprint(Arc<blueprint_editor::BlueprintEditor>),
    Scene(Arc<scene_editor::SceneResourceSnapshot>),
}

impl SavedOpenDocument {
    fn supports(kind: &db::AssetKind) -> bool {
        matches!(kind, db::AssetKind::Blueprint | db::AssetKind::Scene)
            || matches!(kind, db::AssetKind::Custom(domain) if domain == "ui")
    }

    fn decode(source: &cell_project::ProjectSavedOpenPreview) -> Option<Self> {
        match &source.kind {
            db::AssetKind::Custom(kind) if kind == "ui" => ui_editor::UiProjectAdapter::new()
                .decode_layout(&source.bytes)
                .ok()
                .map(|doc| Self::Ui(Arc::new(doc))),
            db::AssetKind::Blueprint => blueprint_editor::BlueprintProjectAdapter::new()
                .decode_graph(&source.bytes, None)
                .ok()
                .map(|(_, graph)| Self::Blueprint(Arc::new(graph))),
            db::AssetKind::Scene => saved_scene(source).map(|scene| Self::Scene(Arc::new(scene))),
            _ => None,
        }
    }
}

fn saved_scene(
    source: &cell_project::ProjectSavedOpenPreview,
) -> Option<scene_editor::SceneResourceSnapshot> {
    use cell_3d::projection::{ProjectionLimits, project_static_scene};
    use editor_resources::read_port::ResourceSourceKey;
    use scene_editor::{SceneResourceSnapshot, SceneRootKind, SceneRuntimeSnapshot};

    let scene = scene_editor::SceneProjectAdapter::new()
        .decode(&source.bytes)
        .ok()?;
    let mut runtime = SceneRuntimeSnapshot::from_scene_document(
        source.project,
        source.asset,
        SceneRootKind::Scene,
        scene,
    )
    .ok()?
    .with_published_source(
        ResourceSourceKey {
            project: source.project,
            asset: source.asset,
            revision: source.revision,
        },
        source.content,
        source.head,
    )
    .ok()?;
    // Only entirely local geometry is eligible. Missing external resources fall
    // through to the ordinary Scene loader with its dependency authorization.
    let limits = ProjectionLimits {
        max_document_entities: 1024,
        max_document_components: 4096,
        max_expanded_entities: 1024,
        max_depth: 128,
        max_draws: 2048,
        ..ProjectionLimits::default()
    };
    runtime.projection =
        project_static_scene(&runtime.scene, &runtime.resources, limits, &|| false).ok()?;
    runtime.resources.generated = runtime.projection.generated.clone();
    runtime
        .prepared
        .prepare_generated(&runtime.projection)
        .ok()?;
    Some(SceneResourceSnapshot {
        runtime: Arc::new(runtime),
        project_revision: cell_project::ProjectRevision::new(source.publication_generation),
        author_revision: source.author_revision,
        author_dirty: false,
        provenance: None,
        stats: Default::default(),
    })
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

pub(super) enum SavedOpenProof {
    Published(cell_project::ProjectSavedOpenPreview),
    Document {
        source: std::sync::Weak<dyn cell_project::ProjectDocumentSessionPort + Send + Sync>,
        baseline: cell_project::ProjectDocumentBaseline,
    },
}

impl SavedOpenProof {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Published(proof) => proof.recheck().is_ok(),
            Self::Document { source, baseline } => source.upgrade().is_some_and(|source| {
                pollster::block_on(source.recheck_saved_document(*baseline)).is_ok()
            }),
        }
    }
}

pub(super) struct NativeOpen {
    provider: ProjectStoreProviderHandle,
    locator: ProjectLocator,
    access: ProjectAccessMode,
    label: String,
    document_project: bool,
    document_source: Option<cell_project::ProjectDocumentProjectHandle>,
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
            document_project: document_project::selected(),
            document_source: None,
        }
    }

    pub(super) async fn start(
        mut self,
        generation: u64,
        selected_at: std::time::Instant,
    ) -> ProjectTaskEvent {
        if self.document_project {
            let source = match self.open_document_source().await {
                Ok(source) => source,
                Err(error) => return failed_open(error),
            };
            let preview = Self::document_preview(&source, generation, selected_at).await;
            self.document_source = Some(source);
            if let Ok(preview) = preview {
                return ProjectTaskEvent::SavedPreviewAvailable {
                    preview: Box::new(preview),
                    open: self,
                };
            }
            return self.restore(selected_at).await;
        }
        let source = self
            .provider
            .read_saved_open_preview(self.locator.clone())
            .await;
        trace_stage(selected_at, "source_read");
        if let Ok(Some(mut proof)) = source
            && let Some(document) = SavedOpenDocument::decode(&proof)
        {
            trace_stage(selected_at, "domain_decoded");
            // Keep the mount and immutable source seal for final delivery. The
            // display model has already consumed the bounded original bytes.
            drop(std::mem::take(&mut proof.bytes));
            let preview = SavedOpenPreview {
                generation,
                project: proof.project,
                asset: proof.asset,
                path: proof.path.as_str().to_owned(),
                revision: proof.author_revision,
                document,
                presented_signal: None,
                proof: SavedOpenProof::Published(proof),
                selected_at,
                presented: false,
            };
            return ProjectTaskEvent::SavedPreviewAvailable {
                preview: Box::new(preview),
                open: self,
            };
        }
        self.restore(selected_at).await
    }

    async fn document_preview(
        source: &cell_project::ProjectDocumentProjectHandle,
        generation: u64,
        selected_at: std::time::Instant,
    ) -> Result<SavedOpenPreview, ProjectTaskFailure> {
        let main =
            document_project::main_asset(source.as_ref()).map_err(ProjectTaskFailure::Session)?;
        let saved = source
            .open_saved_document(main)
            .await
            .map_err(ProjectTaskFailure::Session)?;
        trace_stage(selected_at, "source_read");
        let document = document_project::ui_layout(&saved).map_err(ProjectTaskFailure::Session)?;
        trace_stage(selected_at, "domain_decoded");
        Ok(SavedOpenPreview {
            generation,
            project: saved.baseline.project(),
            asset: main,
            path: saved.asset.path.as_str().to_owned(),
            revision: saved.baseline.document_revision(),
            document: SavedOpenDocument::Ui(Arc::new(document)),
            presented_signal: None,
            proof: SavedOpenProof::Document {
                source: Arc::downgrade(source),
                baseline: saved.baseline,
            },
            selected_at,
            presented: false,
        })
    }

    pub(super) async fn restore(mut self, selected_at: std::time::Instant) -> ProjectTaskEvent {
        if self.document_project {
            return match self.restore_document(selected_at).await {
                Ok((session, main)) => ProjectTaskEvent::NativeOpenFinished {
                    main: Some(main),
                    event: Box::new(ProjectTaskEvent::ProjectOpened {
                        label: format!("{} · {}", self.label, session.manifest().name),
                        session,
                        projects: Vec::new(),
                        browser_state: None,
                        scene_tool_state: None,
                        scene_tool_warning: None,
                    }),
                },
                Err(error) => failed_open(error),
            };
        }
        let session = match self.provider.open_project(self.locator, self.access).await {
            Ok(session) => session,
            Err(error) => return failed_open(ProjectTaskFailure::Store(error)),
        };
        let project = session.manifest().project_id;
        let main = if let Ok(expected_revision) = session.current_project_revision() {
            session
                .query_entrypoint(cell_project::ProjectEntrypointQuery {
                    project,
                    expected_revision,
                    role: "main".into(),
                })
                .await
                .ok()
                .and_then(|v| v.entry)
                .filter(|e| SavedOpenDocument::supports(&e.kind))
                .map(|e| e.asset)
        } else {
            None
        };
        let browser_state = self
            .provider
            .read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY)
            .await
            .ok()
            .flatten()
            .and_then(|bytes| decode_browser_state(&bytes));
        let (scene_tool_state, scene_tool_warning) =
            read_scene_tool_state(&self.provider, project).await;
        ProjectTaskEvent::NativeOpenFinished {
            main,
            event: Box::new(ProjectTaskEvent::ProjectOpened {
                label: format!("{} · {}", self.label, session.manifest().name),
                session,
                projects: Vec::new(),
                browser_state,
                scene_tool_state,
                scene_tool_warning,
            }),
        }
    }

    async fn restore_document(
        &mut self,
        selected_at: std::time::Instant,
    ) -> Result<(ProjectSessionHandle, AssetId), ProjectTaskFailure> {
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
    ) -> Result<(ProjectSessionHandle, AssetId), ProjectTaskFailure> {
        let main =
            document_project::main_asset(source.as_ref()).map_err(ProjectTaskFailure::Session)?;
        let author = source
            .open_document(main)
            .await
            .map_err(ProjectTaskFailure::Session)?;
        let session = document_project::SelectedDocumentPort::new(
            source,
            &author,
            path.to_owned(),
            selected_at,
        )
        .map_err(ProjectTaskFailure::Session)?;
        trace_stage(selected_at, "document_author_verified");
        Ok((Arc::new(session), main))
    }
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
    pub(super) fn open_recovered_main(
        &mut self,
        mut result: ProjectControllerOutcome,
        main: Option<AssetId>,
    ) -> ProjectControllerOutcome {
        if result.error_code.is_none()
            && let (Some(project), Some(asset)) = (self.current_project_id(), main)
        {
            let document = self.open_document(project, asset);
            if document.error_code.is_some() {
                result.error_code = document.error_code;
                result.status = document.status;
            }
        }
        result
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
