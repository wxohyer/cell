//! Tracked project lifecycle through the same provider and normal ProjectOpened consumer.
use super::*;
#[derive(Default)]
pub(super) struct LifecycleControllerState {
    pub active: Option<u64>,
    completed: VecDeque<ProjectLifecycleCompletion>,
}
pub(crate) struct ProjectLifecycleCompletion {
    pub sequence: u64,
    pub project: Option<ProjectId>,
    pub generation: u64,
    pub error: Option<ProjectControllerErrorCode>,
    pub status: String,
}
impl ProjectController {
    pub(crate) fn tracks_automation_lifecycle(&self, sequence: u64) -> bool {
        self.lifecycle.active == Some(sequence)
            || self
                .lifecycle
                .completed
                .iter()
                .any(|c| c.sequence == sequence)
    }
    pub(crate) fn take_automation_lifecycle_completion(
        &mut self,
        sequence: u64,
    ) -> Option<ProjectLifecycleCompletion> {
        let index = self
            .lifecycle
            .completed
            .iter()
            .position(|c| c.sequence == sequence)?;
        self.lifecycle.completed.remove(index)
    }
    pub(super) fn complete_automation_lifecycle(
        &mut self,
        sequence: u64,
        error: Option<ProjectControllerErrorCode>,
        status: String,
    ) {
        if self.lifecycle.active != Some(sequence) {
            return;
        }
        self.lifecycle.active = None;
        if self.lifecycle.completed.len() >= 16 {
            self.lifecycle.completed.pop_front();
        }
        self.lifecycle
            .completed
            .push_back(ProjectLifecycleCompletion {
                sequence,
                project: self.current_project_id(),
                generation: self.session_binding_generation,
                error,
                status,
            });
    }
    pub(crate) fn begin_automation_lifecycle(
        &mut self,
        sequence: u64,
        intent: crate::automation::ProjectIntent,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() || self.lifecycle.active.is_some() {
            return controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::Busy),
                "项目操作正在进行",
            );
        }
        if intent.generation() != self.session_binding_generation {
            return controller_error(ProjectControllerErrorCode::StaleSource, "项目会话已变化");
        }
        let Some(provider) = self.provider.clone() else {
            return controller_error(ProjectControllerErrorCode::Internal, "项目存储服务未就绪");
        };
        self.browser_state_writer.request_flush();
        if !self.browser_state_writer.is_idle() {
            return controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::Busy),
                "浏览器视图状态仍在保存，请稍后切换",
            );
        }
        let old_session = self.session.clone();
        self.lifecycle.active = Some(sequence);
        self.dispatch_task(
            move || async move {
                let result = async {
                    guard_author_state(
                        old_session.as_ref().map(|session| {
                            session.as_ref() as &dyn cell_project::ProjectSessionPort
                        }),
                    )
                    .await?;
                    let (session, label, created) = match intent {
                        crate::automation::ProjectIntent::Create { name, locator, .. } => {
                            let session = cell_project::ProjectLifecycleCommands::trusted_local(
                                provider.as_ref(),
                            )
                            .execute(cell_project::ProjectLifecycleRequest::create(
                                ProjectCreateRequest {
                                    name,
                                    locator: Some(locator),
                                },
                            ))
                            .await
                            .into_session()
                            .map_err(ProjectTaskFailure::Store)?;
                            behavior_author::initialize_new_editor_project(session.as_ref())
                                .await
                                .map_err(ProjectTaskFailure::Internal)?;
                            (session, "创建项目", true)
                        }
                        crate::automation::ProjectIntent::Open {
                            locator, access, ..
                        } => (
                            provider
                                .open_project(locator, access)
                                .await
                                .map_err(ProjectTaskFailure::Store)?,
                            "打开项目",
                            false,
                        ),
                    };
                    let project = session.manifest().project_id;
                    let browser_state = if created {
                        None
                    } else {
                        provider
                            .read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY)
                            .await
                            .ok()
                            .flatten()
                            .and_then(|bytes| decode_browser_state(&bytes))
                    };
                    let (scene_tool_state, scene_tool_warning) = if created {
                        (None, None)
                    } else {
                        read_scene_tool_state(&provider, project).await
                    };
                    Ok::<_, ProjectTaskFailure>(ProjectTaskEvent::ProjectOpened {
                        label: format!("{label} · {}", session.manifest().name),
                        session,
                        projects: Vec::new(),
                        browser_state,
                        scene_tool_state,
                        scene_tool_warning,
                    })
                }
                .await;
                ProjectTaskEvent::LifecycleCompleted {
                    sequence,
                    event: Box::new(result.unwrap_or_else(ProjectTaskEvent::Failed)),
                }
            },
            "正在处理项目生命周期请求…".into(),
        )
    }
}
/// Read the complete current author set, not just the active editor or open tabs.
/// This read-only preflight never turns unsaved work into an implicit Save.
async fn guard_author_state(
    session: Option<&dyn cell_project::ProjectSessionPort>,
) -> Result<(), ProjectTaskFailure> {
    let Some(session) = session else {
        return Ok(());
    };
    let project = session.manifest().project_id;
    let before = session
        .current_explorer_snapshot()
        .map_err(ProjectTaskFailure::Session)?;
    let cursor = session
        .author_cursor()
        .map_err(ProjectTaskFailure::Session)?;
    let catalog = session
        .current_catalog()
        .map_err(ProjectTaskFailure::Session)?;
    if before.project_id != project || catalog.project_id != project {
        return Err(ProjectTaskFailure::Internal("项目会话身份已变化".into()));
    }
    if catalog.assets.len() > 4096 {
        return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
            ProjectSessionErrorCode::BudgetExceeded,
            "project lifecycle",
            "author-set guard exceeds 4096 assets",
        )));
    }
    let expected = cell_project::ProjectRevision::new(before.generation);
    for asset in catalog.assets.values() {
        let read = session
            .read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project,
                    asset: asset.id,
                    expected_project_revision: expected,
                    max_bytes: 32 * 1024 * 1024,
                },
                cell_storage::OperationContext::default(),
            )
            .await;
        match read {
            Ok(doc) if doc.document.dirty || doc.saved_revision.is_none() => {
                return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidRequest,
                    "project lifecycle",
                    "项目存在未保存作者状态，请明确保存或处理后再切换",
                )));
            }
            Ok(_) => {}
            Err(error)
                if error.code() == ProjectSessionErrorCode::Unsupported
                    && asset.current_revision.is_some() => {}
            Err(error) => return Err(ProjectTaskFailure::Session(error)),
        }
    }
    let after = session
        .current_explorer_snapshot()
        .map_err(ProjectTaskFailure::Session)?;
    if after.project_id != project
        || after.generation != before.generation
        || session
            .author_cursor()
            .map_err(ProjectTaskFailure::Session)?
            != cursor
    {
        return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            "project lifecycle",
            "切换前作者状态发生变化",
        )));
    }
    Ok(())
}
