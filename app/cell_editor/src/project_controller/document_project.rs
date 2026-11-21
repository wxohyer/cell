//! Workbench adapter over the selected document's real Project authority.
//! The full-catalog APIs remain unavailable in this document scope.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    AuthorizedAssetEntry, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectCommandResult, ProjectDocumentBaseline, ProjectDocumentBytes,
    ProjectDocumentProjectHandle, ProjectDocumentSessionPort, ProjectDocumentSnapshot,
    ProjectDomainAdapter, ProjectDomainProjectedView, ProjectDomainProjection, ProjectDomainQuery,
    ProjectDomainView, ProjectEditCursor, ProjectEntrypointQuery, ProjectEntrypointView,
    ProjectHistoryState, ProjectPreparedCommand, ProjectRevision, ProjectSessionAdapterPort,
    ProjectSessionCommandPort, ProjectSessionExternalPort, ProjectSessionFuture,
    ProjectSessionQueryPort, ProjectWorkingCopy,
};
use db::{AssetPath, AssetRecord, ProjectManifest, ResourceCatalog};
use std::path::PathBuf;
use ui_editor::layout_document::LayoutDocument;

pub(super) fn selected() -> bool {
    std::env::args_os().any(|arg| arg == "--document-project")
}

pub(super) fn main_asset(
    session: &dyn ProjectDocumentSessionPort,
) -> Result<AssetId, ProjectSessionPortError> {
    session
        .manifest()
        .entrypoints
        .get("main")
        .copied()
        .ok_or_else(|| error(ProjectSessionErrorCode::NotFound, "项目没有主入口文档"))
}

fn error(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "selected document", message)
}

fn unavailable() -> ProjectSessionPortError {
    error(
        ProjectSessionErrorCode::Unsupported,
        "文档会话仅提供已打开的 UI 主入口",
    )
}

pub(super) fn ui_layout(
    document: &ProjectDocumentSnapshot,
) -> Result<LayoutDocument, ProjectSessionPortError> {
    if document.asset.kind != AssetKind::Custom("ui".into()) {
        return Err(unavailable());
    }
    let body = ProjectDocumentBytes::from_working_state(document.working.clone());
    ui_editor::owning_working::project_working_layout(&body)
        .map(|layout| layout.layout_projection())
        .ok_or_else(|| {
            error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 工作集与领域不一致",
            )
        })
}

pub(super) struct SelectedDocumentPort {
    session: ProjectDocumentProjectHandle,
    asset: AssetId,
    path: PathBuf,
    selected_at: std::time::Instant,
    first_edit_accepted: std::sync::atomic::AtomicBool,
}

impl SelectedDocumentPort {
    pub(super) fn new(
        session: ProjectDocumentProjectHandle,
        snapshot: &ProjectDocumentSnapshot,
        path: PathBuf,
        selected_at: std::time::Instant,
    ) -> Result<Self, ProjectSessionPortError> {
        let asset = main_asset(session.as_ref())?;
        if snapshot.asset.id != asset || snapshot.asset.kind != AssetKind::Custom("ui".into()) {
            return Err(unavailable());
        }
        session.authorize_document_view(snapshot.baseline)?;
        Ok(Self {
            session,
            asset,
            path,
            selected_at,
            first_edit_accepted: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn current(&self, asset: AssetId) -> Result<ProjectDocumentSnapshot, ProjectSessionPortError> {
        if asset != self.asset {
            return Err(unavailable());
        }
        self.session.current_open_document(asset)
    }

    fn exact(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<ProjectDocumentSnapshot, ProjectSessionPortError> {
        if project != self.manifest().project_id {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "工程身份已变化",
            ));
        }
        let snapshot = self.current(self.asset)?;
        if snapshot.baseline.project_revision() != revision {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "工程版本已变化",
            ));
        }
        self.session.authorize_document_view(snapshot.baseline)?;
        Ok(snapshot)
    }

    fn command_baseline(
        &self,
        command: &ProjectCommand,
        revision: ProjectRevision,
    ) -> Result<ProjectDocumentBaseline, ProjectSessionPortError> {
        match command {
            ProjectCommand::ApplySemanticAction { asset, .. }
            | ProjectCommand::CommitWorkingCopy { asset, .. }
                if *asset == self.asset => {}
            ProjectCommand::SaveAll => {}
            _ => return Err(unavailable()),
        }
        Ok(self.exact(self.manifest().project_id, revision)?.baseline)
    }

    fn saved_revision_at(
        &self,
        baseline: &ProjectDocumentBaseline,
    ) -> Result<ProjectRevision, ProjectSessionPortError> {
        let state = self.session.state()?;
        if baseline.project_revision().value() != state.author {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "工程作者版本已变化",
            ));
        }
        Ok(ProjectRevision::new(state.saved_through))
    }
}

fn asset_entry(asset: AssetRecord) -> AuthorizedAssetEntry {
    AuthorizedAssetEntry {
        asset: asset.id,
        kind: asset.kind,
        display_name: asset.display_name,
        relative_path: asset.path,
        saved_revision: asset.current_revision,
    }
}

impl ProjectSessionQueryPort for SelectedDocumentPort {
    fn document_session(&self) -> Option<&dyn ProjectDocumentSessionPort> {
        Some(self.session.as_ref())
    }

    fn manifest(&self) -> &ProjectManifest {
        self.session.manifest()
    }

    fn supports_local_paths(&self) -> bool {
        true
    }

    fn query_local_project_root(
        &self,
        project: ProjectId,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, PathBuf> {
        Box::pin(async move {
            self.exact(project, expected_revision)?;
            Ok(self.path.clone())
        })
    }

    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        if self.session.access_mode() != ProjectAccessMode::Writable {
            return Ok(ProjectAccessMode::ReadOnly);
        }
        let document = self.current(self.asset)?;
        match self.session.authorize_document_edit(document.baseline) {
            Ok(()) => Ok(ProjectAccessMode::Writable),
            Err(error) if error.code() == ProjectSessionErrorCode::PermissionDenied => {
                Ok(ProjectAccessMode::ReadOnly)
            }
            Err(error) => Err(error),
        }
    }

    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        Ok(self.session.state()?.dirty)
    }

    fn current_project_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        self.session.current_revision()
    }

    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        let selected = self.current(self.asset)?;
        self.session.authorize_document_view(selected.baseline)?;
        Ok(Some(ProjectEditCursor {
            session: selected.baseline.session(),
            seq: selected.baseline.project_revision().value(),
        }))
    }

    #[cfg(feature = "memory-authoring-test")]
    fn query_session_lifecycle(
        &self,
        project: ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: ProjectEditCursor,
    ) -> Result<cell_project::ProjectSessionLifecycleStatus, ProjectSessionPortError> {
        let current = self.exact(project, ProjectRevision::new(expected_cursor.seq))?;
        let state = self.session.state()?;
        if current.baseline.session() != expected_cursor.session
            || state.author != expected_cursor.seq
            || state.saved_through != expected_revision.value()
        {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "原文档会话已变化",
            ));
        }
        let cursor = |seq| ProjectEditCursor {
            session: current.baseline.session(),
            seq,
        };
        Ok(cell_project::ProjectSessionLifecycleStatus {
            project,
            published_revision: expected_revision,
            cursor: cursor(state.author),
            saved_through: cursor(state.saved_through),
            recovery_synced: cursor(state.recovery_synced),
            unpublished: state.dirty,
            fully_published: !state.dirty && !state.publication_uncertain && !state.save_in_flight,
            save_in_flight: state.save_in_flight,
            publication_uncertain: state.publication_uncertain,
            recovery_required: state.publication_uncertain,
        })
    }

    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        let selected = self.current(self.asset)?;
        self.session.authorize_document_view(selected.baseline)?;
        let project_id = self.manifest().project_id;
        let generation = selected.baseline.project_revision().value();
        let state = if self.access_mode()? == ProjectAccessMode::ReadOnly {
            cell_project::ProjectEntryState::ReadOnly
        } else if selected.dirty {
            cell_project::ProjectEntryState::Dirty
        } else {
            cell_project::ProjectEntryState::Clean
        };
        let root = ProjectEntryRef::Project { id: project_id };
        let mut entries = vec![ProjectEntrySnapshot {
            key: root.clone(),
            parent: None,
            display_name: self.manifest().name.clone(),
            relative_path: None,
            kind: ProjectEntryKind::ProjectRoot,
            state,
        }];
        let mut parent = root;
        let path = selected.asset.path;
        // The selected asset's exact virtual path supplies the displayed ancestry.
        if let Some((ancestors, _)) = path.as_str().rsplit_once('/') {
            let mut prefix = String::new();
            for segment in ancestors.split('/') {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(segment);
                let folder = AssetPath::new(&prefix).map_err(|cause| {
                    error(ProjectSessionErrorCode::InvalidTarget, cause.to_string())
                })?;
                let key = ProjectEntryRef::Folder {
                    path: folder.clone(),
                };
                entries.push(ProjectEntrySnapshot {
                    key: key.clone(),
                    parent: Some(parent),
                    display_name: segment.to_owned(),
                    relative_path: Some(folder),
                    kind: ProjectEntryKind::Folder,
                    state,
                });
                parent = key;
            }
        }
        entries.push(ProjectEntrySnapshot {
            key: ProjectEntryRef::Asset { id: self.asset },
            parent: Some(parent),
            display_name: selected.asset.display_name,
            relative_path: Some(path),
            kind: ProjectEntryKind::Asset {
                asset_kind: selected.asset.kind,
            },
            state,
        });
        Ok(ProjectExplorerSnapshot {
            project_id,
            generation,
            entries,
        })
    }

    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        // Document history activation is a later phase.
        Ok(ProjectHistoryState::default())
    }

    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        Err(unavailable())
    }

    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.exact(project, expected_revision)?;
        if assets.iter().any(|asset| *asset != self.asset) {
            return Err(unavailable());
        }
        Ok(())
    }

    fn read_asset_metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            if asset != self.asset {
                return Err(unavailable());
            }
            Ok(asset_entry(self.exact(project, expected_revision)?.asset))
        })
    }

    fn query_entrypoint(
        &self,
        query: ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, ProjectEntrypointView> {
        Box::pin(async move {
            let selected = self.exact(query.project, query.expected_revision)?;
            Ok(ProjectEntrypointView {
                project: query.project,
                project_revision: query.expected_revision,
                policy_generation: 0,
                entry: (query.role == "main").then(|| asset_entry(selected.asset)),
                role: query.role,
                policy: None,
            })
        })
    }

    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            if request.asset != self.asset {
                return Err(unavailable());
            }
            let selected = self.exact(request.project, request.expected_project_revision)?;
            let bytes = ProjectDocumentBytes::from_working_state(selected.working.clone());
            let size = bytes.size_upper_bound() as u64;
            if size > request.max_bytes {
                return Err(error(
                    ProjectSessionErrorCode::BudgetExceeded,
                    "UI 工作集超过读取预算",
                ));
            }
            context.check(size).map_err(|cause| {
                let code = if matches!(cause, cell_storage::StorageError::Cancelled) {
                    ProjectSessionErrorCode::Cancelled
                } else {
                    ProjectSessionErrorCode::BudgetExceeded
                };
                error(code, cause.to_string())
            })?;
            Ok(ProjectAuthorDocument {
                project: request.project,
                project_revision: request.expected_project_revision,
                asset: request.asset,
                saved_revision: selected.asset.current_revision,
                references: selected.working.referenced_assets().to_vec(),
                document: ProjectWorkingCopy {
                    domain: "cell.ui".into(),
                    revision: selected.baseline.document_revision(),
                    bytes,
                    dirty: selected.dirty,
                },
            })
        })
    }

    fn query_domain(
        &self,
        request: ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, ProjectDomainView> {
        Box::pin(async move {
            let current = self.current(request.asset)?;
            let saved = self.saved_revision_at(&current.baseline)?;
            let mut view = self
                .session
                .query_document(current.baseline, request)
                .await?;
            view.project_revision = saved;
            Ok(view)
        })
    }

    fn query_projected_domain(
        &self,
        request: ProjectDomainQuery,
        projection: ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, ProjectDomainProjectedView> {
        Box::pin(async move {
            let current = self.current(request.asset)?;
            let saved = self.saved_revision_at(&current.baseline)?;
            let mut view = self
                .session
                .query_projected_document(current.baseline, request, projection)
                .await?;
            view.project_revision = saved;
            Ok(view)
        })
    }
}

impl ProjectSessionAdapterPort for SelectedDocumentPort {
    fn register_domain_adapter(
        &self,
        _adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        Err(unavailable())
    }

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(1)
    }

    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(vec!["cell.ui".into()])
    }
}

impl ProjectSessionCommandPort for SelectedDocumentPort {
    fn prepare_command(
        &self,
        command: ProjectCommand,
        _label: String,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        Box::pin(async move {
            let baseline = self.command_baseline(&command, expected_revision)?;
            self.session
                .prepare_document_command(baseline, SystemIdGenerator.generate(), command)
                .await
                .map(ProjectPreparedCommand::document)
        })
    }

    fn apply_prepared(
        &self,
        plan: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            let plan = plan.into_document().ok_or_else(|| {
                error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "命令计划属于其他会话",
                )
            })?;
            let result = self
                .session
                .apply_prepared_document_command(plan)
                .await?
                .result;
            if result.status == ProjectCommandStatus::AcceptedInSession
                && !self.first_edit_accepted.swap(true, Ordering::AcqRel)
            {
                super::saved_open::trace_stage(self.selected_at, "document_first_edit_accepted");
            }
            Ok(result)
        })
    }

    fn execute_command(
        &self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            let plan = self
                .prepare_command(command, label, self.current_project_revision()?)
                .await?;
            self.apply_prepared(plan).await
        })
    }
}

impl ProjectSessionExternalPort for SelectedDocumentPort {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { Err(unavailable()) })
    }
}
