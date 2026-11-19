//! Split Native open into a bounded view of a published document and the ordinary
//! author Session. Only the latter can be installed in the controller's Session slot.
use super::*;

pub(crate) struct SavedOpenPreview {
    pub(crate) generation: u64,
    pub(crate) project: ProjectId,
    pub(crate) asset: AssetId,
    pub(crate) path: String,
    pub(crate) revision: u64,
    pub(crate) layout: Arc<ui_editor::layout_document::LayoutDocument>,
    pub(crate) selected_at: std::time::Instant,
    pub(super) proof: cell_project::ProjectSavedOpenPreview,
    presented: bool,
}

pub(super) struct NativeOpen {
    provider: ProjectStoreProviderHandle,
    locator: ProjectLocator,
    access: ProjectAccessMode,
    label: String,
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
        }
    }

    pub(super) async fn start(
        self,
        generation: u64,
        selected_at: std::time::Instant,
    ) -> ProjectTaskEvent {
        let source = self
            .provider
            .read_saved_open_preview(self.locator.clone())
            .await;
        trace_stage(selected_at, "source_read");
        if let Ok(Some(mut proof)) = source
            && matches!(&proof.kind, db::AssetKind::Custom(kind) if kind == "ui")
            && let Ok(layout) = ui_editor::UiProjectAdapter::new().decode_layout(&proof.bytes)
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
                layout: Arc::new(layout),
                proof,
                selected_at,
                presented: false,
            };
            return ProjectTaskEvent::SavedPreviewAvailable {
                preview: Box::new(preview),
                open: self,
            };
        }
        self.restore().await
    }

    pub(super) async fn restore(self) -> ProjectTaskEvent {
        let session = match self.provider.open_project(self.locator, self.access).await {
            Ok(session) => session,
            Err(error) => {
                if std::env::var_os("CELL_SAVED_PREVIEW_TRACE").is_some() {
                    eprintln!("SAVED_PREVIEW_OPEN_FAILED code={:?}", error.code());
                }
                return ProjectTaskEvent::NativeOpenFinished {
                    event: Box::new(ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error))),
                    main: None,
                };
            }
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
                .filter(|e| matches!(&e.kind, db::AssetKind::Custom(kind) if kind == "ui"))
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
    pub(crate) fn mark_saved_ui_preview_presented(&mut self, generation: u64) {
        if let Some(preview) = self.saved_preview.as_mut()
            && preview.generation == generation
            && !preview.presented
        {
            preview.presented = true;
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
