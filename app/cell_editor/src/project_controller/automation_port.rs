//! Host control projection. The port shares the existing session, never opens another writer.
use super::*;

impl ProjectController {
    pub(crate) fn set_host_completion_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake.clone()));
        self.recent_projects
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.set_breakpoint_completion_waker(wake.clone());
        #[cfg(feature = "memory-authoring-test")]
        self.session_saves.set_completion_waker(Some(wake.clone()));
        // A runtime read waiting for a cancelled editor lane also needs its receipt wake.
        self.images.set_host_waker(wake.clone());
        self.model_previews.set_host_waker(wake.clone());
        self.recipe_previews.set_host_waker(wake.clone());
        #[cfg(feature = "pathtrace")]
        self.recipe_traces.set_host_waker(wake.clone());
        self.author_material_previews.set_host_waker(wake.clone());
        self.material_draft_previews.set_host_waker(wake.clone());
        self.material_previews.set_host_waker(wake.clone());
        self.asset_thumbnails.set_host_waker(wake);
    }

    // Native tests share this session port without enabling the Unix IPC host.
    #[cfg(all(not(target_arch = "wasm32"), any(unix, test)))]
    pub(crate) fn automation_session(&self) -> Option<ProjectSessionHandle> {
        self.session.clone()
    }

    #[cfg(all(not(target_arch = "wasm32"), any(unix, test)))]
    pub(crate) fn automation_generation(&self) -> u64 {
        self.session_binding_generation
    }

    pub(crate) fn local_pending_operation(&self) -> bool {
        self.tasks.is_pending()
            || self.author_read_requested()
            || self.scene.queued_edit.is_some()
            || self.material_author_queued()
            || self.render_recipe_author_queued()
    }

    #[cfg(all(not(target_arch = "wasm32"), any(unix, test)))]
    pub(crate) fn set_external_command_pending(&mut self, pending: bool) {
        self.external_command_pending = pending;
    }

    #[cfg(all(not(target_arch = "wasm32"), any(unix, test)))]
    pub(crate) fn consume_automation_result(
        &mut self,
        project: ProjectId,
        generation: u64,
        result: cell_project::ProjectCommandResult,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project)
            || self.session_binding_generation != generation
        {
            return outcome("原项目自动化命令已完成");
        }
        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
            result,
            label: "自动化命令".into(),
            effects: CommandCompletionEffects::default(),
        })
    }

    #[cfg(all(unix, not(target_arch = "wasm32")))]
    pub(crate) fn consume_automation_result_from_source(
        &mut self,
        project: ProjectId,
        generation: u64,
        source: ProjectSessionHandle,
        result: cell_project::ProjectCommandResult,
    ) -> ProjectControllerOutcome {
        if self
            .session
            .as_ref()
            .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &source))
        {
            // Durable results already belong to their original Core. The retained
            // source must not be confused with another handle for the same project.
            return outcome("原项目自动化发布已完成，当前来源未被替换");
        }
        self.consume_automation_result(project, generation, result)
    }

    #[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
    pub(crate) fn consume_automation_session_result(
        &mut self,
        project: ProjectId,
        generation: u64,
        source: ProjectSessionHandle,
        result: cell_project::ProjectSessionEditResult,
    ) -> ProjectControllerOutcome {
        let current = self.current_project_id() == Some(project)
            && self.session_binding_generation == generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &source));
        if !current {
            if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession {
                // A retired generation may reuse the same Core. Acknowledge the
                // original source without advancing the replacement view lease.
                self.session_recovery.accepted(project, source, &result);
            }
            return outcome("原项目自动化作者操作已完成，当前视图未被替换");
        }
        self.apply_session_history(
            (project, source),
            "自动化作者命令".into(),
            Ok(result),
            None,
            None,
            CommandCompletionEffects::default(),
        )
    }

    #[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
    pub(crate) fn consume_automation_session_save(
        &mut self,
        project: ProjectId,
        generation: u64,
        source: ProjectSessionHandle,
        result: cell_project::ProjectSessionSaveResult,
    ) -> ProjectControllerOutcome {
        let current = self.current_project_id() == Some(project)
            && self.session_binding_generation == generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &source));
        if !current {
            if result.command.status == ProjectCommandStatus::Applied {
                self.record_session_published(project, source, result.saved_through);
            }
            return outcome("原项目自动化保存已完成，当前视图未被替换");
        }
        self.apply_project_session_save(project, source, "自动化保存".into(), Ok(result))
    }
}
