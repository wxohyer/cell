//! One project-level save intent, independent of the selected editor or open tabs.
use super::*;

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

    pub fn save_project(&mut self) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits
            || self.ui_author.session_edits
            || self.scene.session_edits
        {
            return self.save_project_session_edits();
        }
        self.execute(
            ProjectCommand::SaveAll,
            "保存项目",
            CommandCompletionEffects::default(),
        )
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
        self.dispatch_task(
            move || async move {
                let result = session
                    .save_all_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        "保存项目".into(),
                        revision,
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::ProjectSessionSaved {
                    project,
                    session,
                    label: "保存项目".into(),
                    result,
                }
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
        match result {
            Ok(saved) => {
                if saved.command.status == ProjectCommandStatus::Applied {
                    self.record_session_published(project, session, saved.saved_through);
                }
                if self.current_project_id() == Some(project) {
                    self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                        result: saved.command,
                        label,
                        effects: CommandCompletionEffects::default(),
                    })
                } else {
                    outcome("原项目保存已完成")
                }
            }
            Err(error) => scene_port_outcome(error),
        }
    }
}
