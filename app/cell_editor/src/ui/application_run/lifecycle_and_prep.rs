//! CellEditor 应用运行暂停/恢复/停止、延迟安装与准备任务轮询实现。

use super::*;

impl CellEditor {
    pub(in super::super) fn pause_application_run(&mut self) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("项目尚未完成运行准备")?;
        live.scene_presentation.retire_input();
        live.run.pause()?;
        if let Some(canvas) = &mut self.application_run_ui.graph_trial_canvas {
            canvas.pointer_click.cancel();
        }
        live.host
            .synchronize_gate(RunState::Paused)
            .map_err(|error| error.to_string())?;
        self.application_run_ui.status = self
            .application_run_ui
            .visible_diagnostic
            .clone()
            .unwrap_or_else(|| "项目运行已暂停".into());
        Ok(())
    }
    pub(in super::super) fn resume_application_run(&mut self) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("没有可继续的项目运行")?;
        live.run.resume()?;
        if let Some(canvas) = &mut self.application_run_ui.graph_trial_canvas {
            canvas.pointer_click.cancel();
        }
        self.application_run_ui.request_runtime_progress();
        live.scene_presentation.retry_render();
        live.host
            .synchronize_gate(RunState::Running)
            .map_err(|error| error.to_string())?;
        self.application_run_ui.status = self
            .application_run_ui
            .visible_diagnostic
            .clone()
            .unwrap_or_else(|| "项目运行中".into());
        Ok(())
    }
    pub(in super::super) fn stop_application_run(&mut self) {
        let ui_test = self.ui_behavior_test_asset().is_some();
        let quiet_once = matches!(
            self.application_run_ui.purpose,
            crate::application_run_control::RunPurpose::EventOnce(_)
        );
        self.application_run_ui.event_once_started = None;
        self.application_run_ui.event_once_paused = None;
        let restore_test_focus = self
            .application_run_ui
            .view
            .is_some_and(|view| self.declarative.runtime().scene().focused_widget() == Some(view));
        self.application_run_ui.deferred_start_input = None;
        self.application_run_ui.authorization_retry.clear();
        for (_, request) in self.application_run_ui.scene_read_queue.drain(..) {
            request.context.cancellation.cancel();
        }
        if let Some(preparing) = self.application_run_ui.preparing.take() {
            preparing.token.cancel();
            self.application_run_ui.automation_start_outcome =
                Some((preparing.sequence, Err("运行准备已取消".into())));
        }
        let stopped = self.application_run_ui.shared.borrow_mut().take();
        if let Some(mut live) = stopped {
            live.run.stop(&mut live.host);
            if live.authorized {
                let run = live.run.observe().run;
                let messages = live.host.take_outputs();
                for message in &messages {
                    if message.scope.run == run {
                        live.output_window.push(&message.message);
                    }
                }
                self.dispatch_application_messages(run, messages);
            }
            append_run_diagnostics(
                &mut self.run_output,
                &live.run.observe(),
                &mut self.application_run_ui.diagnostic_cursor,
            );
            self.application_run_ui
                .retired_images
                .push(live.scene_presentation.clear());
            if let Some(effect) = live.effect_presentation.take() {
                self.application_run_ui.retired_images.push(effect.image());
            }
        }
        self.application_run_ui.bound_session_generation = None;
        self.application_run_ui.scene_preview = None;
        self.application_run_ui.scene_camera_seed = None;
        self.application_run_ui.waiting_scene_presentation = false;
        self.application_run_ui.status = if self.ui_behavior_test_asset().is_some() {
            "界面测试已停止 · 记录已保留"
        } else {
            "项目运行已终止"
        }
        .into();
        self.run_output.stop();
        self.publish_application_run_diagnostic(None);
        if let Some(canvas) = self.application_run_ui.graph_trial_canvas.take() {
            self.application_run_ui
                .retired_images
                .push(canvas.views.grid_image());
            self.restore_graph_trial_auxiliary(canvas.auxiliary);
        }
        if self.application_run_ui.view.take().is_some() {
            if self.application_run_ui.ui_test_window.is_some() {
                self.close_ui_behavior_test_view(restore_test_focus);
            } else {
                self.with_workbench_mut(|workbench| {
                    workbench.set_exclusive_body(None);
                });
            }
            if !ui_test
                && let Some(outcome) = self.editor_documents.restore_author_after_runtime(
                    &mut self.declarative,
                    &mut self.project_controller,
                )
            {
                self.apply_project_outcome(outcome);
            }
        }
        self.sync_editor_titlebar();
        if ui_test || quiet_once {
            self.application_run_ui.previous_focus_action = None;
            self.application_run_ui.previous_focus = None;
            return;
        }
        let action = self.application_run_ui.previous_focus_action.take();
        let restored = action
            .filter(|(asset, _)| {
                self.project_controller
                    .active_document()
                    .is_some_and(|(current, _)| current == *asset)
            })
            .and_then(|(_, action)| {
                self.editor_titlebar.as_ref().and_then(|(id, _)| {
                    self.declarative
                        .runtime()
                        .scene()
                        .with_widget(*id, |w| {
                            w.as_any()
                                .downcast_ref::<crate::titlebar_toolbar::TitlebarToolbar>()
                                .and_then(|toolbar| toolbar.action_id(action))
                        })
                        .flatten()
                })
            })
            .or_else(|| self.application_run_ui.previous_focus.take());
        self.application_run_ui.previous_focus = None;
        if let Some(id) = restored {
            self.declarative.runtime_mut().focus_widget(id);
        }
    }
    pub(super) fn validate_deferred_application_run(
        &self,
        input: &crate::run_compile::PreparedRunInput,
        pending: &PreparingRun,
    ) -> Result<(), cell_project::ProjectSessionPortError> {
        use cell_project::{ProjectSessionErrorCode as Code, ProjectSessionPortError as Error};
        let conflict = || {
            Error::new(
                Code::RevisionConflict,
                "install run",
                "准备期间作者版本或会话已变化，请重新运行",
            )
        };
        if pending.sequence != self.application_run_ui.next_sequence
            || pending.token.is_cancelled()
            || pending.session_generation
                != self.project_controller.application_session_generation()
            || Some(pending.project) != self.project_controller.current_project_id()
            || pending.project != input.frozen.project
        {
            return Err(conflict());
        }
        let (session, revision, generation) =
            self.project_controller.application_run_install_source()?;
        if revision != input.frozen.project_revision || generation != pending.session_generation {
            return Err(conflict());
        }
        if session.author_cursor()? != input.frozen.author_cursor {
            return Err(conflict());
        }
        let assets = input
            .frozen
            .assets
            .keys()
            .map(|key| key.asset)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        session.authorize_asset_views(input.frozen.project, &assets, input.frozen.project_revision)
    }
    pub(in super::super) fn install_deferred_application_run(&mut self) {
        let Some(ready) = self.application_run_ui.deferred_start_input.as_ref() else {
            return;
        };
        let Some(pending) = self.application_run_ui.preparing.as_ref() else {
            self.application_run_ui.deferred_start_input = None;
            return;
        };
        if pending.sequence != ready.sequence {
            self.application_run_ui.deferred_start_input = None;
            return;
        }
        // Cancellation and session retirement must discard compiled input even
        // while personal preferences are loading or an author retry is delayed.
        if pending.token.is_cancelled()
            || pending.sequence != self.application_run_ui.next_sequence
            || pending.session_generation
                != self.project_controller.application_session_generation()
            || Some(pending.project) != self.project_controller.current_project_id()
        {
            self.stop_application_run();
            return;
        }
        // Keep the existing compiled input and author retry budget intact. The
        // breakpoint task's Host completion waker resumes the preparation lane;
        // no frame, recompilation or global author-busy state is required.
        // A load error ends this wait; installation reports configuration().
        if self.project_controller.breakpoint_load_pending()
            || web_time::Instant::now() < ready.retry_at
        {
            return;
        }
        let Some(mut ready) = self.application_run_ui.deferred_start_input.take() else {
            return;
        };
        let Some(pending) = self.application_run_ui.preparing.as_ref() else {
            return;
        };
        if pending.sequence != ready.sequence {
            return;
        }
        match self.validate_deferred_application_run(&ready.input, pending) {
            Err(error)
                if error.code() == cell_project::ProjectSessionErrorCode::Busy
                    && ready.retries < 8 =>
            {
                let millis = 16u64 << ready.retries.min(3);
                ready.retries += 1;
                ready.retry_at = web_time::Instant::now() + Duration::from_millis(millis);
                self.application_run_ui.deferred_start_input = Some(ready);
            }
            Err(error) => {
                self.application_run_ui.preparing.take();
                self.publish_application_start_failure(ready.sequence, error.to_string());
            }
            Ok(()) => {
                let pending = self.application_run_ui.preparing.take().unwrap();
                match self.install_application_run(
                    ready.input,
                    pending.session_generation,
                    pending.debug_on_start,
                ) {
                    Ok(()) => {
                        self.application_run_ui.automation_start_outcome =
                            Some((pending.sequence, Ok(())))
                    }
                    Err(error) => self.publish_application_start_failure(pending.sequence, error),
                }
            }
        }
    }
    /// Consume preparation receipts independently of visible frames; never tick the VM or clock.
    pub(in super::super) fn service_application_run_preparation(&mut self) -> bool {
        if let Some((key, result)) = self.application_run_ui.authorization_retry.poll() {
            let current = self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    live.run.observe().run == key.run
                        && live.run.observe().state == RunState::Running
                        && self.application_run_ui.bound_session_generation
                            == Some(key.session_generation)
                        && self.project_controller.application_session_generation()
                            == key.session_generation
                        && live.host.has_pending_builtins()
                });
            if current {
                if let Err(error) = result {
                    self.stop_application_run();
                    self.run_output
                        .fail(&format!("运行授权重试任务失败：{error}"));
                } else {
                    // The read result is only a wake. The ordinary continuation
                    // below reauthorizes the current source before any work.
                    self.application_run_ui.request_runtime_progress();
                }
            }
        }
        let before = (
            self.application_run_ui
                .preparing
                .as_ref()
                .map(|p| p.sequence),
            self.application_run_ui.bound_session_generation,
        );
        let mut consumed = false;
        if self
            .application_run_ui
            .bound_session_generation
            .is_some_and(|generation| {
                generation != self.project_controller.application_session_generation()
            })
            || self
                .application_run_ui
                .preparing
                .as_ref()
                .is_some_and(|preparing| {
                    Some(preparing.project) != self.project_controller.current_project_id()
                        || preparing.session_generation
                            != self.project_controller.application_session_generation()
                })
        {
            self.stop_application_run();
        }
        if let Some(completion) = self.application_run_ui.tasks.poll() {
            consumed = true;
            let result =
                completion
                    .map_err(|error| error.to_string())
                    .and_then(|(sequence, result)| {
                        let pending = self
                            .application_run_ui
                            .preparing
                            .as_ref()
                            .ok_or("运行准备已取消")?;
                        if pending.sequence != sequence || pending.token.is_cancelled() {
                            return Err("运行准备回执已过期".into());
                        }
                        result
                    });
            if let Some(preparing) = self.application_run_ui.preparing.as_ref() {
                match result {
                    Ok(input) => {
                        self.application_run_ui.deferred_start_input =
                            Some(crate::application_run_control::DeferredRunInput {
                                sequence: preparing.sequence,
                                input,
                                retries: 0,
                                retry_at: web_time::Instant::now(),
                            });
                    }
                    Err(error) => {
                        let sequence = preparing.sequence;
                        self.application_run_ui.preparing.take();
                        self.application_run_ui.deferred_start_input = None;
                        self.publish_application_start_failure(sequence, error);
                    }
                }
            }
        }
        self.install_deferred_application_run();
        consumed
            || before
                != (
                    self.application_run_ui
                        .preparing
                        .as_ref()
                        .map(|p| p.sequence),
                    self.application_run_ui.bound_session_generation,
                )
    }

    pub(in super::super) fn update_application_run(&mut self, delta: f32) {
        // The normal UI update owns a frame spanning both advances and its
        // actions. Direct driver callers retain one explicit standalone turn.
        let standalone = !self.application_run_ui.library_advance.in_frame();
        if standalone {
            self.application_run_ui.library_advance.begin_frame();
        }
        self.advance_application_runtime(delta, true);
        if standalone {
            self.application_run_ui.library_advance.end_frame();
        }
    }
    pub(in super::super) fn service_application_runtime_progress(&mut self) {
        // A genuine Host notification is an independent driver turn when no UI
        // frame is open. Retire its epoch afterwards; otherwise every future
        // notification would reuse the first turn's expired soft deadline.
        // Service re-entry inside a UI frame still shares that frame's quota.
        let standalone = !self.application_run_ui.library_advance.in_frame();
        if standalone {
            self.application_run_ui.library_advance.begin_frame();
        }
        self.advance_application_runtime(0., false);
        if standalone {
            self.application_run_ui.library_advance.end_frame();
        }
        self.sync_application_output();
        self.run_output.collect();
    }
}
