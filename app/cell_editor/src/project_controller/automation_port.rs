//! Host control projection. The port shares the existing session, never opens another writer.
use super::*;

impl ProjectController {
    pub(crate) fn set_host_completion_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake.clone()));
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
}
