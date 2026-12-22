//! CellEditor 应用运行时推进、安装落地、视口交互转发与场景编码实现。

use super::*;

impl CellEditor {
    pub(super) fn advance_application_runtime(&mut self, delta: f32, presentation: bool) {
        self.service_application_run_preparation();
        // There is no runtime source to authorize without a live run. Keep
        // preparation/receipt draining below, but do not contend with a preview
        // worker for a revision that will never be consumed.
        let source = self
            .application_run_ui
            .shared
            .borrow()
            .is_some()
            .then(|| self.project_controller.application_run_install_source());
        let mut visible_diagnostic = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .filter(|live| {
                matches!(
                    live.run.observe().state,
                    RunState::Stopped | RunState::Faulted | RunState::Paused
                )
            })
            .and(self.application_run_ui.visible_diagnostic.clone());
        if let Some(completion) = self.application_run_ui.scene_tasks.poll() {
            let active_read = self.application_run_ui.scene_read_active.take();
            match completion {
                Ok((run, sequence, result)) => {
                    if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut()
                        && live.run.observe().run == run
                        && let Err(error) = live.host.deliver_scene_preparation(sequence, result)
                    {
                        retain_application_failure(
                            &mut self.run_output,
                            &mut visible_diagnostic,
                            Some(run),
                            "场景准备回执失败",
                            error,
                        );
                    }
                }
                Err(error) => {
                    if let Some((run, sequence)) = active_read
                        && let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut()
                        && live.run.observe().run == run
                    {
                        retain_application_failure(
                            &mut self.run_output,
                            &mut visible_diagnostic,
                            Some(run),
                            "场景准备任务失败",
                            &error,
                        );
                        let _ = live
                            .host
                            .deliver_scene_preparation(sequence, Err(error.to_string()));
                    }
                }
            }
        }
        let mut authorization_error = None;
        let mut authorization_retry = None;
        let mut show_diagnostic_console = false;
        let mut shared = self.application_run_ui.shared.borrow_mut();
        if let Some(live) = shared.as_mut() {
            // Preparation only queues startup. Late notifications cannot take
            // its first time slice, but receipts still drain while debug-paused.
            let may_advance = presentation || live.run.has_started_normal_tick();
            live.authorized = false;
            let mut temporarily_unavailable = source.as_ref().is_some_and(|source| {
                source.as_ref().is_err_and(|error| {
                    matches!(
                        error.code(),
                        cell_project::ProjectSessionErrorCode::Busy
                            | cell_project::ProjectSessionErrorCode::RevisionConflict
                    )
                })
            });
            if let Some(Err(error)) = &source
                && !temporarily_unavailable
            {
                authorization_error = Some(format!("运行来源授权已失效：{error}"));
            }
            if let Some(Ok((session, revision, _))) = &source {
                if *revision != live.run.frozen_input().project_revision {
                    live.run.source_changed();
                }
                match session.author_cursor() {
                    Ok(cursor) if cursor != live.run.frozen_input().author_cursor => {
                        live.run.source_changed()
                    }
                    Ok(_) => {}
                    Err(error)
                        if matches!(
                            error.code(),
                            cell_project::ProjectSessionErrorCode::Busy
                                | cell_project::ProjectSessionErrorCode::RevisionConflict
                        ) =>
                    {
                        temporarily_unavailable = true
                    }
                    Err(error) => {
                        authorization_error = Some(format!("运行作者授权已失效：{error}"))
                    }
                }
                // A Busy cursor cannot be followed by an asset grant in this frame.
                if !temporarily_unavailable && authorization_error.is_none() {
                    let assets = live
                        .run
                        .frozen_input()
                        .assets
                        .keys()
                        .map(|key| key.asset)
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect::<Vec<_>>();
                    match session.authorize_asset_views(
                        live.run.frozen_input().project,
                        &assets,
                        *revision,
                    ) {
                        Ok(()) if !temporarily_unavailable && authorization_error.is_none() => {
                            live.authorized = true
                        }
                        Ok(()) => {}
                        Err(error)
                            if matches!(
                                error.code(),
                                cell_project::ProjectSessionErrorCode::Busy
                                    | cell_project::ProjectSessionErrorCode::RevisionConflict
                            ) =>
                        {
                            temporarily_unavailable = true
                        }
                        Err(error) => {
                            authorization_error = Some(format!("运行授权已失效：{error}"))
                        }
                    }
                }
            }
            if live.authorized {
                self.application_run_ui.authorization_retry.clear();
            } else if temporarily_unavailable
                && authorization_error.is_none()
                && live.run.observe().state == RunState::Running
                && live.host.has_pending_builtins()
            {
                // A genuine suspended builtin exists (possibly from explicit
                // debug execution), so this never bootstraps ordinary startup.
                if let Some(generation) = self.application_run_ui.bound_session_generation {
                    authorization_retry = Some((
                        crate::application_run_authorization_retry::RetryKey {
                            run: live.run.observe().run,
                            session_generation: generation,
                        },
                        live.run.frozen_input().project,
                        source
                            .as_ref()
                            .and_then(|s| s.as_ref().ok())
                            .map(|(_, revision, _)| *revision)
                            .unwrap_or(live.run.frozen_input().project_revision),
                        live.run
                            .frozen_input()
                            .assets
                            .keys()
                            .map(|k| k.asset)
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>(),
                    ));
                }
            }
            if !live.authorized {
                visible_diagnostic = None;
                live.host.scene_host.cancel_camera_navigation();
                live.scene_presentation.retire_input();
                if let Some(owner) = live.focused.take() {
                    let _ = live.host.blur_owner(owner);
                }
                live.platform = Default::default();
                live.flush_input = false;
            }
            // Source admission stays in the editor; the shared driver owns the
            // same budget, completion, domain sampling and VM advance sequence.
            let state = live.run.observe().state;
            let needs_epoch = live.authorized
                && ((may_advance && state == RunState::Running)
                    || (matches!(state, RunState::Running | RunState::Paused)
                        && live.host.builtin_work_ready()));
            let epoch = if needs_epoch {
                self.application_run_ui.library_advance.work_epoch()
            } else {
                None
            };
            if presentation && may_advance && live.authorized && state == RunState::Running {
                live.host
                    .scene_host
                    .set_audio_listener_fallback(live.scene_presentation.audio_listener_pose());
            }
            let dt = Duration::try_from_secs_f32(delta.max(0.)).unwrap_or(Duration::ZERO);
            match live.run.drive_frame(
                &mut live.host.core,
                dt,
                cell_player::driver::AdvanceOptions {
                    authorized: live.authorized,
                    may_advance,
                    presentation,
                },
                epoch,
            ) {
                Ok(report) => {
                    if let Some(tick) = report.tick
                        && self.application_run_ui.event_once_started.is_some()
                    {
                        self.application_run_ui.event_once_steps = self
                            .application_run_ui
                            .event_once_steps
                            .saturating_add(tick.steps);
                    }
                    if report.request_progress {
                        self.application_run_ui.request_runtime_progress();
                    }
                }
                Err(error) => {
                    if let Some(tick) = error.partial_tick
                        && self.application_run_ui.event_once_started.is_some()
                    {
                        self.application_run_ui.event_once_steps = self
                            .application_run_ui
                            .event_once_steps
                            .saturating_add(tick.steps);
                    }
                    retain_application_failure(
                        &mut self.run_output,
                        &mut visible_diagnostic,
                        Some(live.run.observe().run),
                        error.stage.label(),
                        error.message,
                    );
                }
            }
            let observation = live.run.observe();
            let display_enabled = live.host.diagnostic_enabled()
                && matches!(observation.state, RunState::Running | RunState::Paused);
            let stamp = (
                observation.run,
                live.host.diagnostic_generation(),
                live.host.diagnostic_grant_generation(),
                display_enabled,
            );
            if live.authorized && self.application_run_ui.diagnostic_display_stamp != Some(stamp) {
                let snapshot = live
                    .host
                    .diagnostic_snapshot(observation.run, observation.state);
                if !snapshot.rows.is_empty()
                    && self.application_run_ui.diagnostic_output_run != Some(observation.run)
                {
                    self.application_run_ui.diagnostic_output_run = Some(observation.run);
                    show_diagnostic_console = true;
                }
                self.run_output.set_library_progress(Some(snapshot));
                self.application_run_ui.diagnostic_display_stamp = Some(stamp);
            } else if !live.authorized {
                self.run_output.set_library_progress(None);
                self.application_run_ui.diagnostic_display_stamp = None;
            }
            let ui_access = live
                .authorized
                .then(|| {
                    live.host
                        .ui_value_snapshot(observation.run, observation.state)
                })
                .flatten();
            if ui_access.is_some()
                && self.application_run_ui.diagnostic_output_run != Some(observation.run)
            {
                self.application_run_ui.diagnostic_output_run = Some(observation.run);
                show_diagnostic_console = true;
            }
            self.run_output.set_library_ui_access(ui_access);
            let animator_access = live
                .authorized
                .then(|| {
                    live.host
                        .scene_animator_snapshot(observation.run, observation.state)
                })
                .flatten();
            if animator_access.is_some()
                && self.application_run_ui.diagnostic_output_run != Some(observation.run)
            {
                self.application_run_ui.diagnostic_output_run = Some(observation.run);
                show_diagnostic_console = true;
            }
            self.run_output.set_library_animator_access(animator_access);
            let public_access = live
                .authorized
                .then(|| {
                    live.host
                        .public_number_snapshot(observation.run, observation.state)
                })
                .flatten();
            if public_access.is_some()
                && self.application_run_ui.diagnostic_output_run != Some(observation.run)
            {
                self.application_run_ui.diagnostic_output_run = Some(observation.run);
                show_diagnostic_console = true;
            }
            self.run_output
                .set_library_public_number_access(public_access);

            append_run_diagnostics(
                &mut self.run_output,
                &observation,
                &mut self.application_run_ui.diagnostic_cursor,
            );
            self.application_run_ui.status = match observation.state {
                RunState::Running if observation.source_stale => "项目运行中 · 作者来源已变化",
                RunState::Running => "项目运行中",
                RunState::Paused => "项目运行已暂停",
                RunState::Completed => "项目运行已完成",
                RunState::Stopped => "项目运行已终止",
                RunState::Faulted => "项目运行故障",
                RunState::Preparing => "正在准备项目运行",
            }
            .into();
            if matches!(
                self.application_run_ui.purpose,
                crate::application_run_control::RunPurpose::UiTest(_)
            ) {
                self.application_run_ui.status = self
                    .application_run_ui
                    .status
                    .replace("项目运行", "界面测试");
            }
            if live.authorized
                && self.application_run_ui.bound_session_generation
                    == Some(self.project_controller.application_session_generation())
                && Some(live.run.frozen_input().project)
                    == self.project_controller.current_project_id()
                && let Some(diagnostic) = observation
                    .diagnostics
                    .last()
                    .filter(|_| visible_diagnostic.is_none())
            {
                let detail = diagnostic.message.strip_prefix("effect ").and_then(|text| {
                    text.strip_suffix(" must execute through flow before its data output is read")
                }).map(|source| format!("读取了尚未执行的节点输出。请检查执行线，读取变量可改用 Get。节点 {source}"));
                let message = super::automation_runtime::bounded_start_diagnostic(&format!(
                    "运行诊断：{}",
                    detail.as_deref().unwrap_or(&diagnostic.message)
                ));
                self.application_run_ui.status = message.clone();
                visible_diagnostic = Some(message);
            }
            for request in live.host.scene_host.take_preparation_requests() {
                self.application_run_ui
                    .scene_read_queue
                    .push_back((live.run.observe().run, request));
            }
        }
        let authorized = shared.as_ref().is_some_and(|live| live.authorized);
        drop(shared);
        if let Some((key, project, revision, assets)) = authorization_retry
            && let Some(session) = self
                .project_controller
                .application_authorization_retry_source(project, key.session_generation)
            && let Err(error) = self
                .application_run_ui
                .authorization_retry
                .request(key, session, project, revision, assets)
        {
            self.stop_application_run();
            self.run_output
                .fail(&format!("运行授权重试派发失败：{error}"));
        }
        if show_diagnostic_console {
            self.show_run_output();
            self.refresh_ui_test_layer_context();
        }
        // Busy source/cursor/authorization probes leave the original immutable read queued.
        // No failed receipt or new grant is fabricated; the next eligible frame retries it.
        // Terminal failures below retire the run and cancel its queued requests normally.
        if authorized && !self.application_run_ui.scene_tasks.is_pending() {
            while let Some((run, request)) = self.application_run_ui.scene_read_queue.pop_front() {
                if request.context.cancellation.is_cancelled() {
                    continue;
                }
                let input = self
                    .application_run_ui
                    .shared
                    .borrow()
                    .as_ref()
                    .filter(|live| live.run.observe().run == run)
                    .map(|live| live.host.frozen_input().clone());
                let Some(input) = input else {
                    request.context.cancellation.cancel();
                    continue;
                };
                let sequence = request.sequence;
                let result = if let Some(Ok((session, _, _))) = &source {
                    let session = session.clone();
                    let cache = self.project_controller.application_resource_cache();
                    self.application_run_ui
                        .scene_tasks
                        .dispatch(move || async move {
                            let result = crate::frozen_scene_input::prepare_scene_with_cache(
                                &input.frozen,
                                session.as_ref(),
                                request.key,
                                request.context,
                                Some(cache),
                            )
                            .await;
                            (run, sequence, result)
                        })
                        .map_err(|e| e.to_string())
                } else {
                    Err("场景准备的项目会话已结束".into())
                };
                match result {
                    Ok(_) => self.application_run_ui.scene_read_active = Some((run, sequence)),
                    Err(error) => {
                        retain_application_failure(
                            &mut self.run_output,
                            &mut visible_diagnostic,
                            Some(run),
                            "场景准备派发失败",
                            &error,
                        );
                        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut()
                            && live.run.observe().run == run
                        {
                            let _ = live.host.deliver_scene_preparation(sequence, Err(error));
                        }
                    }
                }
                break;
            }
        }
        if presentation {
            self.apply_application_focus_intents();
        }
        if let Some(error) = authorization_error {
            let run = self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .map(|live| live.run.observe().run);
            retain_application_failure(
                &mut self.run_output,
                &mut visible_diagnostic,
                run,
                "运行授权失败",
                &error,
            );
            self.stop_application_run();
            self.application_run_ui.status = error;
        }
        self.publish_application_run_diagnostic(visible_diagnostic);
        self.finish_event_once_if_ready();
        if presentation && let Some(view) = self.application_run_ui.view {
            crate::application_run_surface::ApplicationRunSurface::invalidate_changed_view(
                self.declarative.runtime_mut().scene_mut(),
                view,
            );
        }
    }
    pub(super) fn install_application_run(
        &mut self,
        input: Arc<crate::run_compile::PreparedRunInput>,
        generation: u64,
        debug_on_start: bool,
    ) -> Result<(), String> {
        let breakpoint_bindings = crate::debug_breakpoints::binding::bind_configuration(
            self.project_controller.breakpoint_configuration()?,
            &input,
        )?;
        let mut scene_presentation =
            crate::runtime_scene_surface::RuntimeScenePresentation::default();
        scene_presentation.set_display_quality(self.render_quality.profile());
        if input.entry == crate::run_compile::RunEntryKind::Scene {
            let scene = input
                .scenes
                .get(&input.frozen.root)
                .ok_or("运行根场景未准备")?;
            let plan = cell_player::scene::camera::RunCameraPlan::from_source(
                &scene.source.scene,
                &scene.source.projection,
                self.application_run_ui.scene_camera_seed,
            )?;
            scene_presentation.install_camera_plan(plan);
        }
        let registry = crate::author_run_service::runtime_registry()?;
        let ui_host = crate::runtime_ui_host::RuntimeUiHost::new(
            input.clone(),
            registry,
            self.declarative.runtime().scene().font_atlas(),
            self.declarative.runtime().scene().image_atlas(),
            self.declarative.theme(),
        );
        let mut host =
            crate::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui_host)?;
        host.set_runtime_progress_waker(self.application_run_ui.runtime_progress_waker.clone());
        host.scene_host.set_audio_device(self.audio_device.clone());
        host.scene_host
            .set_audio_listener_fallback(scene_presentation.audio_listener_pose());
        let mut bounds = math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        self.with_workbench_mut(|workbench| {
            let rect = workbench.bounds();
            bounds = math::Rect::from_min_max(
                rect.min + Vec2::new(0., workbench.style().title_bar_height.min(rect.height())),
                rect.max,
            );
        });
        for region in ["main", "left", "right"] {
            host.set_region_size(region, Vec2::new(bounds.width(), bounds.height()))
                .map_err(|error| error.to_string())?;
        }
        host.scene_preview = self.application_run_ui.scene_preview.is_some();
        host.scene_host.gate_effect_presentation = !matches!(
            self.application_run_ui.purpose,
            crate::application_run_control::RunPurpose::EventOnce(_)
        );
        #[cfg(test)]
        let mut run = crate::application_run::ApplicationRun::start_with_test_limits(
            input.clone(),
            &mut host,
            breakpoint_bindings.policies.clone(),
            self.application_run_ui
                .test_run_limits
                .clone()
                .unwrap_or_default(),
        )?;
        #[cfg(not(test))]
        let mut run = crate::application_run::ApplicationRun::start_with_debug_policies(
            input.clone(),
            &mut host,
            breakpoint_bindings.policies.clone(),
        )?;
        run.session_mut().set_pause_on_execution_limit(true);
        self.breakpoint_binding.installed(
            run.observe().run,
            self.project_controller.application_session_generation(),
            breakpoint_bindings,
        );
        let debug_lease = if debug_on_start {
            let epoch = self
                .application_run_ui
                .library_advance
                .work_epoch()
                .ok_or("运行驱动预算代次耗尽")?;
            host.begin_library_advance_for_epoch(epoch);
            match run.debug_on_start(self.application_run_ui.next_sequence, &mut host) {
                Ok(lease) => {
                    if let Err(error) = host.synchronize_gate(RunState::Paused) {
                        run.stop(&mut host);
                        return Err(error.to_string());
                    }
                    lease
                }
                Err(error) => {
                    run.stop(&mut host);
                    return Err(error);
                }
            }
        } else {
            None
        };
        if let Some(message) = self.declarative.output().id("blueprint-messages") {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(message, |widget| {
                    if let Some(host) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::blueprint_messages::BlueprintMessages>(
                    ) {
                        host.message.destroy(None);
                    }
                });
        }
        let run_id = run.observe().run;
        let source_name = input
            .frozen
            .assets
            .get(&input.frozen.root)
            .map(|source| {
                source
                    .path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or(source.path.as_str())
            })
            .unwrap_or("当前资源")
            .to_owned();
        let quiet_once = matches!(
            self.application_run_ui.purpose,
            crate::application_run_control::RunPurpose::EventOnce(_)
        );
        let graph_trial_canvas = match self.build_graph_trial_canvas(&input) {
            Ok(canvas) => canvas,
            Err(error) => {
                run.stop(&mut host);
                return Err(error);
            }
        };
        let mut surface_id = None;
        let label = if quiet_once {
            self.application_run_ui.event_once_started = Some(web_time::Instant::now());
            self.application_run_ui.event_once_paused = None;
            self.application_run_ui.event_once_steps = 0;
            format!("触发事件一次 · {source_name}")
        } else if let Some((canvas, views)) = graph_trial_canvas {
            surface_id = Some(canvas.id());
            self.with_workbench_mut(|workbench| {
                workbench.set_exclusive_body(Some(canvas));
            });
            self.application_run_ui.graph_trial_canvas = Some(views);
            format!("图试跑 · {source_name}")
        } else {
            let surface = crate::application_run_surface::ApplicationRunSurface::widget(
                self.application_run_ui.shared.clone(),
            );
            surface_id = Some(surface.id());
            if let Some(asset) = self.ui_behavior_test_asset() {
                if let Err(error) = self.install_ui_behavior_test_view(surface, asset, run_id) {
                    run.stop(&mut host);
                    return Err(error);
                }
                format!("界面 · {source_name}")
            } else {
                self.with_workbench_mut(|workbench| {
                    workbench.set_exclusive_body(Some(surface));
                });
                format!("运行 · {source_name}")
            }
        };
        self.run_output
            .register_runtime_sources(run_id, &input.frozen);
        self.run_output.begin(run_id, &label);
        self.application_run_ui.diagnostic_output_run = None;
        self.application_run_ui.diagnostic_display_stamp = None;
        let (effect_presentation, effect_presentation_error) =
            if input.entry == crate::run_compile::RunEntryKind::Effect && !quiet_once {
                let prepared = host.prepared_input();
                let presentation = prepared
                    .effects
                    .get(&prepared.frozen.root)
                    .ok_or_else(|| "冻结的特效资源未准备".to_string())
                    .and_then(|asset| {
                        crate::runtime_effect_surface::RuntimeEffectPresentation::new(asset)
                    });
                match presentation {
                    Ok(effect) => (Some(effect), None),
                    Err(error) => {
                        let message = format!("独立特效试跑未开启画面：{error}");
                        self.run_output.push_error(Some(run_id), &message);
                        (None, Some(message))
                    }
                }
            } else {
                (None, None)
            };
        *self.application_run_ui.shared.borrow_mut() = Some(LiveApplicationUi {
            output_window: crate::run_observation::RunOutputWindow::new(run_id),
            run,
            host,
            scene_presentation,
            scene_presentation_owner: None,
            effect_presentation,
            effect_presentation_error,
            bounds,
            regions: BTreeMap::new(),
            focused: None,
            platform: Default::default(),
            surface_visible: self.application_run_ui.graph_trial_canvas.is_none(),
            window_focused: self.declarative.runtime().scene().is_window_focused(),
            flush_input: false,
            authorized: true,
        });
        self.application_run_ui.bound_session_generation = Some(generation);
        self.application_run_ui.view = surface_id;
        if input.entry == crate::run_compile::RunEntryKind::Effect
            && self.application_run_ui.graph_trial_canvas.is_some()
        {
            self.open_particle_trial_panels();
        }
        self.application_run_ui.status = if self.ui_behavior_test_asset().is_some() {
            "界面测试中"
        } else {
            "项目运行中"
        }
        .into();
        if let Some(id) = surface_id {
            self.declarative.runtime_mut().focus_widget(id);
        }
        self.refresh_ui_test_layer_context();
        if debug_on_start && let Err(error) = self.adopt_debug_start(debug_lease) {
            // Runtime installation already succeeded and its real startup
            // task remains paused. A transient inspection/panel failure
            // cannot turn that accepted run into a failed startup receipt.
            self.application_run_ui.status =
                format!("运行已在启动边界暂停，调试面板暂不可用：{error}");
            self.show_project_message(
                "run-prompt",
                self.application_run_ui.status.clone(),
                eui::MessageKind::Warning,
                false,
            );
        }
        Ok(())
    }

    pub(in super::super) fn apply_application_viewport_action(
        &mut self,
        action: &UiAction,
    ) -> bool {
        let Some(view) = self.application_run_ui.view else {
            return false;
        };
        if action.source != view {
            return false;
        }
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return false;
        };
        if !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != RunState::Running
            || live.host.scene_host.active_scene().is_none()
        {
            return false;
        }
        let result = live.scene_presentation.apply_action(action, view);
        drop(shared);
        match result {
            Ok(changed) => changed,
            Err(error) => {
                let message = format!("运行视图操作失败：{error}");
                self.application_run_ui.status = message.clone();
                self.show_application_prompt(message);
                false
            }
        }
    }
    pub(in super::super) fn encode_application_scene(
        &mut self,
        post: &mut eui_winit::UiSurfaceGpuFrame<'_>,
    ) {
        for image in self.application_run_ui.retired_images.drain(..) {
            post.frame.images.unregister(image);
        }
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return;
        };
        let Some(owner) = live.host.scene_host.active_scene() else {
            if live.scene_presentation_owner.take().is_some() {
                live.scene_presentation.release_image(&mut post.frame);
            }
            if live.authorized
                && live.surface_visible
                && let Some(effect) = live.effect_presentation.as_mut()
                && !effect.failed()
            {
                let rendered = live
                    .host
                    .effect_host
                    .sample_frame(live.run.root_owner())
                    .and_then(|sample| effect.encode(&mut post.frame, live.bounds, sample));
                match rendered {
                    Ok(true) => self.application_run_ui.request_runtime_progress(),
                    Ok(false) => {}
                    Err(error) => {
                        effect.unavailable();
                        live.effect_presentation_error = Some(format!("运行特效绘制失败：{error}"));
                        retain_application_failure(
                            &mut self.run_output,
                            &mut self.application_run_ui.visible_diagnostic,
                            Some(live.run.observe().run),
                            "运行特效绘制失败",
                            error,
                        );
                    }
                }
            }
            return;
        };
        if !live.authorized || !live.surface_visible {
            return;
        }
        let source = match live.host.scene_host.render_source(owner) {
            Ok(source) => source,
            Err(error) => {
                retain_scene_render_failure(
                    &mut self.run_output,
                    &mut self.application_run_ui.visible_diagnostic,
                    &mut self.application_run_ui.status,
                    live,
                    format!("场景已失效：{error}"),
                );
                return;
            }
        };
        if live.scene_presentation_owner != Some(owner) {
            let initialized = live.scene_presentation.arrange(live.bounds).and_then(|_| {
                let snapshot =
                    cell_player::scene::execution::SceneRenderSource::render_snapshot(&source)
                        .ok_or("运行场景尚未就绪")?;
                let plan = cell_player::scene::camera::RunCameraPlan::from_source(
                    &snapshot.source.scene,
                    snapshot.projection,
                    self.application_run_ui.scene_camera_seed,
                )?;
                live.scene_presentation.install_camera_plan(plan);
                Ok(())
            });
            if let Err(error) = initialized {
                retain_scene_render_failure(
                    &mut self.run_output,
                    &mut self.application_run_ui.visible_diagnostic,
                    &mut self.application_run_ui.status,
                    live,
                    format!("观察范围无效：{error}"),
                );
                return;
            }
            live.scene_presentation_owner = Some(owner);
        }
        let receipt = source.presentation_receipt();
        let waiting = source.waiting_animators();
        let textures = match cell_player::scene::execution_view::resolve_world_textures(
            post,
            live.host.world_ui_outputs(owner),
        ) {
            Ok(t) => t,
            Err(error) => {
                retain_scene_render_failure(
                    &mut self.run_output,
                    &mut self.application_run_ui.visible_diagnostic,
                    &mut self.application_run_ui.status,
                    live,
                    error,
                );
                return;
            }
        };
        match live
            .scene_presentation
            .encode(&mut post.frame, live.bounds, &source, &textures)
        {
            Err(error) => {
                retain_scene_render_failure(
                    &mut self.run_output,
                    &mut self.application_run_ui.visible_diagnostic,
                    &mut self.application_run_ui.status,
                    live,
                    error,
                );
            }
            Ok(true) => {
                live.host.scene_host.effects_presented(receipt);
                if self.application_run_ui.waiting_scene_presentation
                    && self.application_run_ui.visible_diagnostic.is_none()
                {
                    self.application_run_ui.status =
                        if live.run.observe().state == RunState::Paused {
                            "已暂停"
                        } else if self.application_run_ui.scene_preview.is_some() {
                            "场景预览中"
                        } else {
                            "项目运行中"
                        }
                        .into();
                    self.application_run_ui.waiting_scene_presentation = false;
                }
            }
            Ok(false) => {
                if waiting > 0 && self.application_run_ui.visible_diagnostic.is_none() {
                    self.application_run_ui.status =
                        "正在准备机械/特效首帧，相关动画等待呈现".into();
                    self.application_run_ui.waiting_scene_presentation = true;
                }
            }
        }
    }
}
