//! One project-level save intent, independent of the selected editor or open tabs.
use super::*;
use cell_project::{
    ProjectCommandResult, ProjectDocumentCommandOutcome, ProjectDocumentCommandTicket,
};
#[cfg(feature = "memory-authoring-test")]
#[path = "settings_save.rs"]
pub(super) mod settings_save;

fn save_is_isolated(changes: &[cell_project::ProjectChange], target: AssetId) -> bool {
    use cell_project::ProjectChange;
    let mut target_revision = false;
    for change in changes {
        match change {
            ProjectChange::ResourceSavedSelectionChanged { .. } => {}
            ProjectChange::AssetRevisionChanged {
                asset,
                before: Some(_),
                ..
            } if *asset == target => target_revision = true,
            ProjectChange::WorkingCopyChanged {
                asset,
                dirty: false,
            } if *asset == target => {}
            _ => return false,
        }
    }
    changes.is_empty() || target_revision
}

impl ProjectController {
    pub fn create_checkpoint(&mut self) -> ProjectControllerOutcome {
        self.execute(
            ProjectCommand::CreateCheckpoint {
                message: "Cell Editor manual checkpoint".into(),
            },
            "创建检查点",
            CommandCompletionEffects::default(),
        )
    }

    pub(super) fn queued_effect_save_denial(&self) -> Option<ProjectControllerOutcome> {
        self.effect_author_queued().then(|| {
            scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "特效修改正在确认，本次未保存；确认后请重新保存",
            )
        })
    }

    pub fn save_project(&mut self) -> ProjectControllerOutcome {
        if let Some(outcome) = self.queued_effect_save_denial() {
            return outcome;
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits
            || self.ui_author.session_edits
            || self.scene.session_edits
            || self.scene.authoring_mode == ProjectAuthoringMode::Session
        {
            return self.save_project_session_edits();
        }
        self.execute(
            ProjectCommand::SaveAll,
            "保存项目",
            CommandCompletionEffects::default(),
        )
    }

    pub fn save_project_as(&mut self, selection: ProjectSelection) -> ProjectControllerOutcome {
        if let Some(outcome) = self.queued_effect_save_denial() {
            return outcome;
        }
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍候");
        }
        if let Some(outcome) = self.guard_document_recovery_transition() {
            return outcome;
        }
        let Some(source) = self.session.clone() else {
            return outcome("当前没有打开的项目");
        };
        let Some(provider) = self.provider.clone() else {
            return outcome("项目存储服务未就绪");
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ProjectSelection::NativePath(path) = selection else {
                return outcome("Desktop 另存为需要原生 .cell 路径");
            };
            let root = std::path::PathBuf::from(path);
            let name = root
                .file_stem()
                .and_then(|value| value.to_str())
                .filter(|value| !value.is_empty())
                .unwrap_or("Untitled")
                .to_owned();
            self.dispatch_task(
                move || async move {
                    let request = ProjectCreateRequest {
                        name,
                        locator: Some(ProjectLocator::DesktopPath(root.clone())),
                    };
                    let selected_at = std::time::Instant::now();
                    match cell_project::ProjectLifecycleCommands::trusted_local(provider.as_ref())
                        .save_project_as_document_project(source.as_ref(), request)
                        .await
                    {
                        Ok(new_source) => match document_project::SelectedDocumentPort::mount(
                            new_source,
                            None,
                            Some(root),
                            selected_at,
                        ) {
                            Ok(session) => {
                                saved_open::document_opened_event("另存为", session, None)
                            }
                            Err(error) => {
                                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))
                            }
                        },
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    }
                },
                "正在以最新格式另存为项目…".into(),
            )
        }
        #[cfg(target_arch = "wasm32")]
        {
            let ProjectSelection::WebProjectName(name) = selection else {
                return outcome("Web 另存为需要逻辑项目名称");
            };
            let pending = format!("正在另存为 Web 项目“{}”…", name.trim());
            let known = self.web.projects.clone();
            let flush = self.browser_state_writer.flush(Duration::from_secs(2));
            self.dispatch_task(
                move || async move {
                    let result = async {
                        if !flush.await {
                            return Err(ProjectTaskFailure::Internal(
                                "浏览器状态仍在保存，暂未另存为项目，请稍后重试".into(),
                            ));
                        }
                        let new_source = cell_project::ProjectLifecycleCommands::trusted_local(
                            provider.as_ref(),
                        )
                        .save_project_as_document_project(
                            source.as_ref(),
                            ProjectCreateRequest {
                                name,
                                locator: None,
                            },
                        )
                        .await
                        .map_err(ProjectTaskFailure::Store)?;
                        finish_web_document_open(&provider, new_source, known, "另存为", false)
                            .await
                    }
                    .await;
                    result.unwrap_or_else(ProjectTaskEvent::Failed)
                },
                pending,
            )
        }
    }

    // Keep the exact ticket through a failed publication. Only the workbench
    // that issued this SaveAll may consume its recovered result.
    pub(super) fn dispatch_document_save(
        &mut self,
        source: ProjectSessionHandle,
        only_asset: Option<AssetId>,
    ) -> ProjectControllerOutcome {
        if let Some(outcome) = self.queued_effect_save_denial() {
            return outcome;
        }
        if let Some(outcome) = self.retry_document_save() {
            return outcome;
        }
        self.dispatch_task(
            move || async move {
                let prepare = async {
                    let revision = source.current_project_revision()?;
                    source
                        .prepare_command(ProjectCommand::SaveAll, "保存项目".into(), revision)
                        .await
                }
                .await;
                let plan = match prepare {
                    Ok(plan) => plan,
                    Err(error) => {
                        return ProjectTaskEvent::ProjectSaveCompleted(Box::new(
                            ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                        ));
                    }
                };
                // v3 has a single publication ticket. A toolbar save may use it
                // only when the complete frozen plan changes this document alone.
                if let Some(target) = only_asset
                    && !save_is_isolated(&plan.preview().changes, target)
                {
                    return ProjectTaskEvent::ProjectSaveCompleted(Box::new(
                        ProjectTaskEvent::Failed(ProjectTaskFailure::Session(
                            ProjectSessionPortError::new(
                                ProjectSessionErrorCode::InvalidRequest,
                                "document save",
                                "包含新资源或其他未保存修改，请使用“保存项目”",
                            ),
                        )),
                    ));
                }
                let Some(ticket) = plan.document_project_result_ticket() else {
                    return ProjectTaskEvent::ProjectSaveCompleted(Box::new(
                        ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(
                            "缺少项目保存票据".into(),
                        )),
                    ));
                };
                // Apply once. The document port reports a failed install as
                // RecoveryRequired and retains the original frozen publication.
                // A rejected preparation or a stale baseline needs no retry.
                let result = source
                    .document_session()
                    .expect("document save source")
                    .apply_prepared_project_command(plan)
                    .await;
                ProjectTaskEvent::DocumentProjectSaved {
                    source,
                    ticket,
                    result,
                }
            },
            "正在保存项目…".into(),
        )
    }

    pub(super) fn retry_document_save(&mut self) -> Option<ProjectControllerOutcome> {
        let (source, ticket) = self.document_recovery.pending_save.clone()?;
        if self.tasks.is_pending() {
            return Some(outcome("正在核实上次保存…"));
        }
        Some(self.dispatch_task(
            move || async move {
                let document = source
                    .document_session()
                    .expect("original document save source");
                let recovered = async {
                    let mut state = document.query_command_result(ticket.clone()).await?;
                    if matches!(state, ProjectDocumentCommandOutcome::AwaitingRecovery) {
                        document.flush_document_recovery().await?;
                        state = document.query_command_result(ticket.clone()).await?;
                    }
                    Ok::<_, ProjectSessionPortError>(state)
                }
                .await;
                let failure = |code, message| {
                    ProjectSessionPortError::new(code, "recover project save", message)
                };
                let result = match recovered {
                    Ok(ProjectDocumentCommandOutcome::Synced { result }) => Ok(result),
                    Ok(ProjectDocumentCommandOutcome::NotCommitted) => Err(failure(
                        ProjectSessionErrorCode::InvalidRequest,
                        "已确认上次保存未提交，请重新保存".to_owned(),
                    )),
                    Ok(ProjectDocumentCommandOutcome::Expired) => Err(failure(
                        ProjectSessionErrorCode::ResultDetailsExpired,
                        "上次保存的回执已退役，请核对当前保存状态".to_owned(),
                    )),
                    Ok(_) => Err(failure(
                        ProjectSessionErrorCode::RecoveryRequired,
                        "尚未取得上次保存的完整回执".to_owned(),
                    )),
                    Err(error) => Err(failure(
                        ProjectSessionErrorCode::RecoveryRequired,
                        error.to_string(),
                    )),
                };
                ProjectTaskEvent::DocumentProjectSaved {
                    source,
                    ticket,
                    result,
                }
            },
            "正在核实上次保存…".into(),
        ))
    }

    pub(super) fn finish_document_save(
        &mut self,
        source: ProjectSessionHandle,
        ticket: ProjectDocumentCommandTicket,
        result: Result<ProjectCommandResult, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        let event = match result {
            Ok(result) => {
                self.document_recovery.pending_save = None;
                if !self
                    .session
                    .as_ref()
                    .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &source))
                {
                    self.confirm_consumed_document_result(source, result);
                    return outcome("原项目保存已完成");
                }
                ProjectTaskEvent::CommandCompleted {
                    result,
                    label: "保存项目".into(),
                    effects: CommandCompletionEffects::default(),
                }
            }
            Err(error) if error.code() == ProjectSessionErrorCode::RecoveryRequired => {
                self.document_recovery.pending_save = Some((source, ticket));
                return ProjectControllerOutcome {
                    project_save_completed: true,
                    ..controller_error(
                        ProjectControllerErrorCode::Session(error.code()),
                        format!(
                            "上次保存尚未确认，已保留修改。恢复写入后请再次保存以完成原请求。{error}"
                        ),
                    )
                };
            }
            Err(error) => {
                self.document_recovery.pending_save = None;
                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))
            }
        };
        self.apply_task_event(ProjectTaskEvent::ProjectSaveCompleted(Box::new(event)))
    }

    #[cfg(feature = "memory-authoring-test")]
    fn save_project_session_edits(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::NotFound, "未打开项目");
        };
        let current = match session.current_explorer_snapshot() {
            Ok(current) if current.project_id == session.manifest().project_id => current,
            Ok(_) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "项目保存目标已切换",
                );
            }
            Err(error) => return scene_port_outcome(error),
        };
        let cursor = match session.edit_cursor() {
            Ok(cursor) => cursor,
            Err(error) => return scene_port_outcome(error),
        };
        let project = current.project_id;
        let revision = cell_project::ProjectRevision::new(current.generation);
        self.dispatch_session_save(
            move || async move {
                let result = session
                    .save_all_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        "保存项目".into(),
                        revision,
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::ProjectSaveCompleted(Box::new(
                    ProjectTaskEvent::ProjectSessionSaved {
                        project,
                        session,
                        label: "保存项目".into(),
                        result,
                    },
                ))
            },
            "正在保存项目会话…".into(),
        )
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn apply_project_session_save(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionSaveResult, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        // An empty SaveAll uses the same strict Validated/no-changes receipt
        // handling as DocumentSave, without acknowledging a new save frontier.
        self.apply_document_session_publication(project, session, label, result)
    }
}
