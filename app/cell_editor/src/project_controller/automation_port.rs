//! Host control projection. The port shares the existing session, never opens another writer.
use super::*;

impl ProjectController {
    pub(crate) fn set_host_completion_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake.clone()));
        #[cfg(not(target_arch = "wasm32"))]
        self.document_recovery
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.authoring.blueprint_capabilities.set_host_waker(wake.clone());
        self.authoring.asset_creation.set_host_waker(wake.clone());
        self.recent_projects
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.set_breakpoint_completion_waker(wake.clone());
        // A runtime read waiting for a cancelled editor lane also needs its receipt wake.
        self.previews.images.set_host_waker(wake.clone());
        self.previews.model_previews.set_host_waker(wake.clone());
        self.previews.recipe_previews.set_host_waker(wake.clone());
        #[cfg(feature = "pathtrace")]
        self.previews.recipe_traces.set_host_waker(wake.clone());
        #[cfg(feature = "pathtrace")]
        self.previews.model_traces.set_host_waker(wake.clone());
        self.previews.author_material_previews.set_host_waker(wake.clone());
        self.previews.material_draft_previews.set_host_waker(wake.clone());
        self.previews.material_previews.set_host_waker(wake.clone());
        self.previews.asset_thumbnails.set_host_waker(wake);
    }

    // Both native transport and the opt-in Browser diagnostic query observe the
    // actual bound Session; neither opens a second project authority.
    #[cfg(any(
        all(not(target_arch = "wasm32"), any(unix, test)),
        all(target_arch = "wasm32", feature = "read-scale-benchmark")
    ))]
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
            || self.effect_author_queued()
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
            effects: CommandCompletionEffects {
                external_result_owner: true,
                ..Default::default()
            },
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
        if self.current_project_id() != Some(project)
            || self.session_binding_generation != generation
            || self
                .session
                .as_ref()
                .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &source))
        {
            // The retained source may be another handle for the same project.
            if result.status == ProjectCommandStatus::AcceptedInSession {
                self.request_document_recovery(source, result.revision.value());
                return outcome("原项目自动化编辑已接受");
            }
            return outcome("原项目自动化命令已完成");
        }
        self.consume_automation_result(project, generation, result)
    }



}
