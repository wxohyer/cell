//! Host control projection. The port shares the existing session, never opens another writer.
use super::*;

impl ProjectController {
    pub(crate) fn set_host_completion_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake.clone()));
        #[cfg(not(target_arch = "wasm32"))]
        self.document_recovery
            .tasks
            .set_completion_waker(Some(wake.clone()));
        self.blueprint_capabilities.set_host_waker(wake.clone());
        self.asset_creation.set_host_waker(wake.clone());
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
        #[cfg(feature = "pathtrace")]
        self.model_traces.set_host_waker(wake.clone());
        self.author_material_previews.set_host_waker(wake.clone());
        self.material_draft_previews.set_host_waker(wake.clone());
        self.material_previews.set_host_waker(wake.clone());
        self.asset_thumbnails.set_host_waker(wake);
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
        let observed_cursor = source
            .edit_cursor()
            .ok()
            .or_else(|| current.then_some(self.scene.session_cursor).flatten());
        let retired_epoch =
            observed_cursor.is_some_and(|cursor| cursor.session != result.to.session);
        if !current || retired_epoch {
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
        let observed_cursor = source
            .edit_cursor()
            .ok()
            .or_else(|| current.then_some(self.scene.session_cursor).flatten());
        let retired_epoch =
            observed_cursor.is_some_and(|cursor| cursor.session != result.saved_through.session);
        if !current || retired_epoch {
            if result.command.status == ProjectCommandStatus::Applied {
                self.record_session_published(project, source, result.saved_through);
            }
            return outcome("原项目自动化保存已完成，当前视图未被替换");
        }
        self.apply_project_session_save(project, source, "自动化保存".into(), Ok(result))
    }
    #[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
    pub(crate) fn consume_automation_session_discard(
        &mut self,
        project: ProjectId,
        generation: u64,
        source: ProjectSessionHandle,
        result: cell_project::ProjectSessionDiscardResult,
    ) -> ProjectControllerOutcome {
        let current = self.current_project_id() == Some(project)
            && self.application_source_is_current(&source, generation);
        // The original authority has already installed this definite result.
        // Recovery ownership must consume it even after a view/source switch.
        let warning = (result.command.status == ProjectCommandStatus::Applied)
            .then(|| self.session_recovery.discarded(project, &source, &result))
            .and_then(Result::err);
        let retired_epoch = source
            .edit_cursor()
            .ok()
            .is_some_and(|cursor| cursor.session != result.to.session)
            || (current
                && self.scene.session_cursor.is_some_and(|cursor| {
                    cursor.session != result.from.session && cursor.session != result.to.session
                }));
        if !current || retired_epoch {
            let mut completed = outcome("原项目放弃未保存修改已完成，当前视图未被替换");
            if let Some(warning) = warning {
                completed
                    .status
                    .push_str(&format!("；恢复调度需核实：{warning}"));
                completed.error_code = Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired,
                ));
            }
            return completed;
        }
        let applied = result.command.status == ProjectCommandStatus::Applied;
        let mut completed = self.apply_task_event(ProjectTaskEvent::CommandCompleted {
            result: result.command,
            label: "放弃未保存修改".into(),
            effects: CommandCompletionEffects::default(),
        });
        if applied {
            self.retire_session_lifecycle_projections();
            if let Err(error) = self.activate_production_authoring() {
                completed
                    .status
                    .push_str(&format!("；作者投影待刷新：{error}"));
                completed.error_code = Some(ProjectControllerErrorCode::Session(error.code()));
            }
        }
        if let Some(warning) = warning {
            completed
                .status
                .push_str(&format!("；恢复调度需核实：{warning}"));
            completed.error_code = Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RecoveryRequired,
            ));
        }
        completed
    }

    #[cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
    pub(crate) fn consume_automation_session_recovery(
        &mut self,
        project: ProjectId,
        generation: u64,
        source: ProjectSessionHandle,
        report: cell_project::session_recovery::RecoveryRestoreReport,
        expected_cursor: cell_project::ProjectEditCursor,
    ) -> ProjectControllerOutcome {
        // A sequence-only restore report cannot identify a later edit epoch.
        // Observe the original completed identity before touching current views.
        if let Err(error) =
            self.session_recovery
                .restored_exact(project, source.clone(), &report, expected_cursor)
        {
            let mut completed = outcome(format!("原项目恢复已完成；恢复调度需核实：{error}"));
            completed.error_code = Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RecoveryRequired,
            ));
            return completed;
        }
        if self.current_project_id() != Some(project)
            || !self.application_source_is_current(&source, generation)
        {
            return outcome("原项目的未保存修改已恢复，当前视图未被替换");
        }
        // Reuse the GUI recovery installation path; only projections are retired.
        // No pending command future or already-applied receipt is discarded.
        let activation = self.activate_production_authoring();
        let mut completed = self.install_recovered_projection(project, &source, generation);
        if let Err(error) = activation {
            completed
                .status
                .push_str(&format!("；作者投影待刷新：{error}"));
            completed.error_code = Some(ProjectControllerErrorCode::Session(error.code()));
        }
        completed
    }
}
