//! Device-independent control intents for the frozen application run.
use super::*;
pub(super) use crate::application_run_control::AuthorStartGate;
use crate::application_run_control::{LiveApplicationUi, PreparingRun};

use cell_runtime::RunState;
use eui::UiAction;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
const RUN_VIEW: &str = "application-run";
impl CellEditor {
    pub(super) fn current_live_gate(&self) -> AuthorStartGate {
        if self.project_controller.has_pending_author_operation() {
            return AuthorStartGate::Pending;
        }
        let scene = self.declarative.runtime().scene();
        let toolbar_draft = self.editor_titlebar.as_ref().is_some_and(|(id, _)| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<crate::titlebar_toolbar::TitlebarToolbar>()
                        .is_some_and(|toolbar| toolbar.has_unconfirmed_draft())
                })
                .unwrap_or(false)
        });
        if toolbar_draft
            || self.ui_inspector_rows.has_unconfirmed_draft(scene)
            || self.author_views.has_unconfirmed_canvas_draft(scene)
            || self.blueprint_inspector_rows.has_unconfirmed_draft(scene)
            || self.blueprint_views.has_unconfirmed_draft(scene)
            || self.scene_ui.has_unconfirmed_author_draft(scene)
            || self.editor_documents.scene_draft().is_some()
        {
            AuthorStartGate::DraftActive
        } else {
            AuthorStartGate::Ready
        }
    }
    pub(super) fn author_start_gate(&self) -> AuthorStartGate {
        match (self.application_run_ui.gate, self.current_live_gate()) {
            (AuthorStartGate::Pending, _) | (_, AuthorStartGate::Pending) => {
                AuthorStartGate::Pending
            }
            (AuthorStartGate::DraftActive, _) | (_, AuthorStartGate::DraftActive) => {
                AuthorStartGate::DraftActive
            }
            _ => AuthorStartGate::Ready,
        }
    }
    pub(super) fn start_application_run(&mut self) -> Result<(), String> {
        self.start_application_target(None)
    }
    pub(super) fn start_application_graph(
        &mut self,
        graph: crate::blueprint_actions::BlueprintEditContext,
    ) -> Result<(), String> {
        if self.project_controller.blueprint_edit_context() != Some(graph) {
            return Err("图试跑来源已过期".into());
        }
        self.start_application_target(Some(graph))
    }
    pub(super) fn application_graph_target(
        &self,
    ) -> Option<(crate::blueprint_actions::BlueprintEditContext, u64)> {
        if let Some(preparing) = &self.application_run_ui.preparing {
            return preparing.graph.map(|graph| (graph, preparing.sequence));
        }
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref()?;
        if !matches!(
            live.run.observe().state,
            RunState::Running | RunState::Paused
        ) {
            return None;
        }
        live.host
            .frozen_input()
            .trial_graph
            .map(|graph| (graph, self.application_run_ui.next_sequence))
    }
    fn start_application_target(
        &mut self,
        graph: Option<crate::blueprint_actions::BlueprintEditContext>,
    ) -> Result<(), String> {
        if self.project_settings.is_open() {
            return Err("请先完成或取消项目设置，再运行".into());
        }
        match self.author_start_gate() {
            AuthorStartGate::Ready => {}
            AuthorStartGate::DraftActive => return Err("请先确认或取消当前编辑，再运行项目".into()),
            AuthorStartGate::Pending => return Err("请等待作者操作的确切回执，再运行项目".into()),
        }
        if self.scene_run.active() {
            return Err("请先终止当前场景预览".into());
        }
        if self.application_run_ui.running() {
            return Err("项目已在运行，请先终止后重新运行".into());
        }
        if self.application_run_ui.tasks.is_pending() {
            return Err("上一轮运行准备正在结束，请稍候".into());
        }
        if self.application_run_ui.shared.borrow().is_some() {
            self.stop_application_run();
        }
        let (session, revision, generation) = self.project_controller.application_run_source()?;
        let project = session.manifest().project_id;
        let sequence = self
            .application_run_ui
            .next_sequence
            .checked_add(1)
            .ok_or("运行准备序号已耗尽")?;
        self.application_run_ui.next_sequence = sequence;
        let context = cell_storage::OperationContext::default()
            .with_priority(cell_storage::OperationPriority::High);
        let token = context.cancellation.clone();
        self.application_run_ui.preparing = Some(PreparingRun {
            sequence,
            project,
            session_generation: generation,
            token,
            graph,
        });
        self.application_run_ui.automation_start_outcome = None;
        let specs = ::blueprint::builtin_operation_specs();
        let cache = self.project_controller.application_resource_cache();
        let result = self.application_run_ui.tasks.dispatch(move || async move {
            let result = async {
                // Only immutable reads may retry Busy. Every attempt retains the original
                // project revision, author cursor and cancellation lease.
                let cursor = read_run_cursor(session.as_ref(), &context).await?;
                let mut attempts = 0u8;
                let input = loop {
                    context.check(0).map_err(|error| error.to_string())?;
                    if read_run_cursor(session.as_ref(), &context).await? != cursor {
                        return Err("运行准备期间作者游标已变化".into());
                    }
                    let result = if let Some(graph) = graph {
                        crate::run_input::resolve_asset(
                            session.as_ref(),
                            graph.asset,
                            revision,
                            crate::run_input::RunReadPolicy::ConfirmedAuthor,
                            Default::default(),
                            context.clone(),
                        )
                        .await
                    } else {
                        crate::run_input::resolve_main(
                            session.as_ref(),
                            revision,
                            crate::run_input::RunReadPolicy::ConfirmedAuthor,
                            Default::default(),
                            context.clone(),
                        )
                        .await
                    };
                    match result {
                        Ok(input) if input.author_cursor == cursor => break input,
                        Ok(_) => return Err("运行准备期间作者游标已变化".into()),
                        Err(error)
                            if error.code() == cell_project::ProjectSessionErrorCode::Busy
                                && attempts < 8 =>
                        {
                            attempts += 1;
                            crate::project_controller::yield_scene_batch().await;
                        }
                        Err(error) => return Err(error.to_string()),
                    }
                };
                context.check(0).map_err(|error| error.to_string())?;
                let mut prepared = if let Some(graph) = graph {
                    crate::run_compile::prepare_graph_trial(Arc::new(input), &specs, graph)?
                } else {
                    crate::run_compile::prepare_run(Arc::new(input), &specs)?
                };
                if matches!(
                    prepared.entry,
                    crate::run_compile::RunEntryKind::Scene
                        | crate::run_compile::RunEntryKind::Prefab
                ) {
                    let key = prepared.frozen.root;
                    let scene = crate::frozen_scene_input::prepare_scene_with_cache(
                        &prepared.frozen,
                        session.as_ref(),
                        key,
                        context.clone(),
                        Some(cache),
                    )
                    .await?;
                    prepared.scenes.insert(key, Arc::new(scene));
                }
                context.check(0).map_err(|error| error.to_string())?;
                Ok(Arc::new(prepared))
            }
            .await;
            (sequence, result)
        });
        if let Err(error) = result {
            self.application_run_ui.preparing = None;
            self.application_run_ui.automation_start_outcome =
                Some((sequence, Err(error.to_string())));
            return Err(error.to_string());
        }
        self.application_run_ui.status = if graph.is_some() {
            "正在冻结当前图与依赖…"
        } else {
            "正在冻结主入口与依赖…"
        }
        .into();
        Ok(())
    }
    pub(super) fn pause_application_run(&mut self) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("项目尚未完成运行准备")?;
        live.scene_presentation.retire_input();
        live.run.pause()?;
        live.host
            .synchronize_gate(RunState::Paused)
            .map_err(|error| error.to_string())?;
        self.application_run_ui.status = "项目运行已暂停".into();
        Ok(())
    }
    pub(super) fn resume_application_run(&mut self) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("没有可继续的项目运行")?;
        live.run.resume()?;
        live.host
            .synchronize_gate(RunState::Running)
            .map_err(|error| error.to_string())?;
        self.application_run_ui.status = "项目运行中".into();
        Ok(())
    }
    pub(super) fn stop_application_run(&mut self) {
        for (_, request) in self.application_run_ui.scene_read_queue.drain(..) {
            request.context.cancellation.cancel();
        }
        if let Some(preparing) = self.application_run_ui.preparing.take() {
            preparing.token.cancel();
            self.application_run_ui.automation_start_outcome =
                Some((preparing.sequence, Err("运行准备已取消".into())));
        }
        if let Some(mut live) = self.application_run_ui.shared.borrow_mut().take() {
            live.run.stop(&mut live.host);
            self.application_run_ui
                .retired_scene_images
                .push(live.scene_presentation.clear());
        }
        self.application_run_ui.bound_session_generation = None;
        self.application_run_ui.status = "项目运行已终止".into();
        if self.application_run_ui.view.take().is_some() {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.editor_documents.tabs,
                |widget| {
                    if let Some(grid) = widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::WorkbenchViewGrid>()
                    {
                        grid.close_view(RUN_VIEW);
                    }
                },
            );
            if let Some(outcome) = self
                .editor_documents
                .restore_author_after_runtime(&mut self.declarative, &mut self.project_controller)
            {
                self.apply_project_outcome(outcome);
            }
        }
    }
    pub(super) fn update_application_run(&mut self, delta: f32) {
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
            if let Some(preparing) = self.application_run_ui.preparing.take() {
                match result {
                    Ok(input) => {
                        let current = self.project_controller.application_run_source();
                        let valid =
                            current
                                .as_ref()
                                .is_ok_and(|(session, revision, generation)| {
                                    *revision == input.frozen.project_revision
                                        && *generation == preparing.session_generation
                                        && session.manifest().project_id == input.frozen.project
                                        && session.author_cursor().ok()
                                            == Some(input.frozen.author_cursor)
                                });
                        if !valid {
                            self.application_run_ui.status =
                                "准备期间作者版本或会话已变化，请重新运行".into();
                            self.application_run_ui.automation_start_outcome = Some((
                                preparing.sequence,
                                Err(self.application_run_ui.status.clone()),
                            ));
                        } else if let Err(error) =
                            self.install_application_run(input, preparing.session_generation)
                        {
                            self.application_run_ui.status = format!("项目运行准备失败：{error}");
                            self.application_run_ui.automation_start_outcome =
                                Some((preparing.sequence, Err(error)));
                        } else {
                            self.application_run_ui.automation_start_outcome =
                                Some((preparing.sequence, Ok(())));
                        }
                    }
                    Err(error) => {
                        self.application_run_ui.status = format!("项目运行准备失败：{error}");
                        self.application_run_ui.automation_start_outcome =
                            Some((preparing.sequence, Err(error)));
                    }
                }
            }
        }
        let source = self.project_controller.application_run_source();
        if let Some(completion) = self.application_run_ui.scene_tasks.poll() {
            let active_read = self.application_run_ui.scene_read_active.take();
            match completion {
                Ok((run, sequence, result)) => {
                    if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
                        if live.run.observe().run == run {
                            if let Err(error) =
                                live.host.scene_host.deliver_preparation(sequence, result)
                            {
                                self.application_run_ui.status =
                                    format!("场景准备回执失败：{error}");
                            }
                        }
                    }
                }
                Err(error) => {
                    self.application_run_ui.status = format!("场景准备任务失败：{error}");
                    if let Some((run, sequence)) = active_read {
                        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
                            if live.run.observe().run == run {
                                let _ = live
                                    .host
                                    .scene_host
                                    .deliver_preparation(sequence, Err(error.to_string()));
                            }
                        }
                    }
                }
            }
        }
        let mut authorization_error = None;
        let mut shared = self.application_run_ui.shared.borrow_mut();
        if let Some(live) = shared.as_mut() {
            live.authorized = false;
            if let Ok((session, revision, _)) = &source {
                if *revision != live.run.frozen_input().project_revision
                    || session.author_cursor().ok() != Some(live.run.frozen_input().author_cursor)
                {
                    live.run.source_changed();
                }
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
                    Ok(()) => live.authorized = true,
                    Err(error)
                        if matches!(
                            error.code(),
                            cell_project::ProjectSessionErrorCode::Busy
                                | cell_project::ProjectSessionErrorCode::RevisionConflict
                        ) => {}
                    Err(error) => authorization_error = Some(format!("运行授权已失效：{error}")),
                }
            }
            if !live.authorized {
                if let Some(owner) = live.focused.take() {
                    let _ = live.host.blur_owner(owner);
                }
                live.platform = Default::default();
                live.flush_input = false;
            }
            if live.authorized && live.run.observe().state == RunState::Running {
                if let Err(error) = live.host.pump(live.run.session_mut()) {
                    self.application_run_ui.status = format!("运行对象安装失败：{error}");
                    live.run.stop(&mut live.host);
                }
                if let Err(error) = live
                    .host
                    .scene_host
                    .advance(live.run.session(), f64::from(delta.max(0.)))
                {
                    self.application_run_ui.status = format!("场景采样失败：{error}");
                    let _ = live.run.pause();
                }
                let dt = Duration::try_from_secs_f32(delta.max(0.)).unwrap_or(Duration::ZERO);
                if let Err(error) = live.run.tick(dt, &mut live.host) {
                    self.application_run_ui.status = format!("项目运行失败：{error}");
                    live.run.stop(&mut live.host);
                }
                if let Err(error) = live.host.pump(live.run.session_mut()) {
                    self.application_run_ui.status = format!("运行对象安装失败：{error}");
                    live.run.stop(&mut live.host);
                }
            }
            self.application_run_ui.status = match live.run.observe().state {
                RunState::Running if live.run.observe().source_stale => {
                    "项目运行中 · 作者来源已变化"
                }
                RunState::Running => "项目运行中",
                RunState::Paused => "项目运行已暂停",
                RunState::Completed => "项目运行已完成",
                RunState::Stopped => "项目运行已终止",
                RunState::Faulted => "项目运行故障",
                RunState::Preparing => "正在准备项目运行",
            }
            .into();
            for request in live.host.scene_host.take_preparation_requests() {
                self.application_run_ui
                    .scene_read_queue
                    .push_back((live.run.observe().run, request));
            }
        }
        drop(shared);
        if !self.application_run_ui.scene_tasks.is_pending() {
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
                let result = if let Ok((session, _, _)) = &source {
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
                        self.application_run_ui.status = format!("场景准备派发失败：{error}");
                        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
                            if live.run.observe().run == run {
                                let _ = live
                                    .host
                                    .scene_host
                                    .deliver_preparation(sequence, Err(error));
                            }
                        }
                    }
                }
                break;
            }
        }
        self.apply_application_focus_intents();
        if let Some(error) = authorization_error {
            self.stop_application_run();
            self.application_run_ui.status = error;
        }
        if let Some(view) = self.application_run_ui.view {
            crate::application_run_surface::ApplicationRunSurface::invalidate_changed_view(
                self.declarative.runtime_mut().scene_mut(),
                view,
            );
        }
    }
    fn install_application_run(
        &mut self,
        input: Arc<crate::run_compile::PreparedRunInput>,
        generation: u64,
    ) -> Result<(), String> {
        let mut registry = eui::WidgetFactoryRegistry::default();
        eui_components::register_declarative_factories(&mut registry)
            .map_err(|error| error.to_string())?;
        let ui_host = crate::runtime_ui_host::RuntimeUiHost::new(
            input.clone(),
            Arc::new(registry),
            self.declarative.runtime().scene().font_atlas(),
            self.declarative.runtime().scene().image_atlas(),
            self.declarative.theme(),
        );
        let mut host =
            crate::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui_host)?;
        let bounds = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.editor_documents.tabs, |widget| widget.bounds())
            .ok_or("运行工作区未挂载")?;
        for region in ["main", "left", "right"] {
            host.set_region_size(region, Vec2::new(bounds.width(), bounds.height()))
                .map_err(|error| error.to_string())?;
        }
        let caption = if input.trial_graph.is_some() {
            "图试跑"
        } else {
            "项目运行"
        };
        let mut run = crate::application_run::ApplicationRun::start(input, &mut host)?;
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
        let surface = crate::application_run_surface::ApplicationRunSurface::new(
            self.application_run_ui.shared.clone(),
        );
        let id = surface.id();
        let inserted = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.editor_documents.tabs, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::WorkbenchViewGrid>()
                    .expect("editor grid");
                let group = grid
                    .active_group_key()
                    .map(str::to_owned)
                    .unwrap_or_else(|| "main".into());
                if grid.group_count() == 0 {
                    grid.add_group(&group);
                }
                grid.close_view(RUN_VIEW);
                let inserted = grid.add_view(
                    &group,
                    eui_components::WorkbenchView::new(RUN_VIEW, caption, surface).closable(false),
                );
                if inserted {
                    grid.set_active_view(&group, RUN_VIEW);
                }
                inserted
            })
            .unwrap_or(false);
        if !inserted {
            run.stop(&mut host);
            return Err("运行区域无法挂载，候选已清理".into());
        }
        *self.application_run_ui.shared.borrow_mut() = Some(LiveApplicationUi {
            run,
            host,
            scene_presentation: Default::default(),
            scene_presentation_owner: None,
            bounds,
            regions: BTreeMap::new(),
            focused: None,
            platform: Default::default(),
            surface_visible: true,
            window_focused: self.declarative.runtime().scene().is_window_focused(),
            flush_input: false,
            authorized: true,
        });
        self.application_run_ui.bound_session_generation = Some(generation);
        self.application_run_ui.view = Some(id);
        self.application_run_ui.status = "项目运行中".into();
        self.declarative.runtime_mut().focus_widget(id);
        Ok(())
    }

    pub(super) fn apply_application_viewport_action(&mut self, action: &UiAction) -> bool {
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
            || live.host.scene_host.active_scene().is_none()
        {
            return false;
        }
        match live.scene_presentation.apply_action(action, view) {
            Ok(changed) => changed,
            Err(error) => {
                self.application_run_ui.status = format!("运行视图操作失败：{error}");
                false
            }
        }
    }
    pub(super) fn encode_application_scene(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) {
        for image in self.application_run_ui.retired_scene_images.drain(..) {
            frame.images.unregister(image);
        }
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return;
        };
        let Some(owner) = live.host.scene_host.active_scene() else {
            if live.scene_presentation_owner.take().is_some() {
                live.scene_presentation.release_image(frame);
            }
            return;
        };
        if !live.authorized || !live.surface_visible {
            return;
        }
        let source = match live.host.scene_host.render_source(owner) {
            Ok(source) => source,
            Err(error) => {
                self.application_run_ui.status = format!("运行场景已失效：{error}");
                return;
            }
        };
        if live.scene_presentation_owner != Some(owner) {
            if let Err(error) = live.scene_presentation.arrange(live.bounds).and_then(|_| {
                let bounds =
                    scene_editor_frontend::scene_execution::SceneRenderSource::render_snapshot(
                        &source,
                    )
                    .and_then(|snapshot| snapshot.projection.bounds);
                live.scene_presentation.fit(bounds)
            }) {
                self.application_run_ui.status = format!("运行场景观察范围无效：{error}");
                return;
            }
            live.scene_presentation_owner = Some(owner);
        }
        if let Err(error) = live.scene_presentation.encode(frame, live.bounds, &source) {
            self.application_run_ui.status = format!("运行场景绘制失败：{error}");
            let _ = live.run.pause();
        }
    }
}

impl CellEditor {
    pub(super) fn application_clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        if self.declarative.runtime().scene().focused_widget() != self.application_run_ui.view {
            return None;
        }
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref()?;
        if live.bounds.width() <= 0.
            || live.bounds.height() <= 0.
            || !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != RunState::Running
        {
            return None;
        }
        live.host.driver(live.focused?).ok()?.clipboard_context()
    }
    pub(super) fn finish_application_input_batch(&mut self) {
        if let Some(view) = self.application_run_ui.view {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(view, |widget| {
                    if let Some(surface) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::application_run_surface::ApplicationRunSurface>(
                    ) {
                        surface.finish_input_batch();
                    }
                });
        }
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            for entry in live.host.renderables() {
                if let Ok(driver) = live.host.driver_mut(entry.owner) {
                    driver.finish_input_batch();
                }
            }
        }
    }
    pub(super) fn merge_application_platform(&mut self, frame: &mut UiFrame) {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return;
        };
        let mut platform = std::mem::take(&mut live.platform);
        if live.bounds.width() > 0.
            && live.bounds.height() > 0.
            && live.authorized
            && live.surface_visible
            && live.window_focused
            && self.declarative.runtime().scene().focused_widget() == self.application_run_ui.view
            && live.run.observe().state == RunState::Running
        {
            frame.ime_position = platform.ime_position;
            if platform.cursor_icon.is_some() {
                frame.cursor_icon = platform.cursor_icon;
            }
            frame
                .clipboard_requests
                .append(&mut platform.clipboard_requests);
            if platform.clipboard_text.is_some() {
                frame.clipboard_text = platform.clipboard_text;
            }
        }
        frame.animations_active |= platform.animations_active;
    }
}

impl CellEditor {
    fn apply_application_focus_intents(&mut self) {
        let mut focus_outer = None;
        let mut shared = self.application_run_ui.shared.borrow_mut();
        if let Some(live) = shared.as_mut() {
            let intents = if live.authorized || live.run.observe().state != RunState::Running {
                live.host.take_focus_intents()
            } else {
                Vec::new()
            };
            let outer_focus = self.declarative.runtime().scene().focused_widget();
            if live.authorized
                && live.surface_visible
                && live.window_focused
                && live.run.observe().state == RunState::Running
                && (outer_focus.is_none() || outer_focus == self.application_run_ui.view)
            {
                for intent in intents {
                    if live.host.input_lease(intent.owner).ok() != Some(intent) {
                        continue;
                    }
                    if let Some(previous) = live.focused.filter(|owner| *owner != intent.owner) {
                        let _ = live.host.blur_owner(previous);
                    }
                    if let Ok(driver) = live.host.driver_mut(intent.owner) {
                        if driver.set_host_focus(true).is_err() {
                            continue;
                        }
                    }
                    live.focused = Some(intent.owner);
                    focus_outer = self.application_run_ui.view;
                }
            }
        }
        drop(shared);
        if let Some(view) = focus_outer {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(view);
        }
    }
}

impl CellEditor {
    pub(super) fn application_input_owned(&self) -> bool {
        self.application_run_ui
            .view
            .is_some_and(|view| self.declarative.runtime().scene().focused_widget() == Some(view))
            && self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| live.surface_visible)
    }
}

/// A transient writer lock is retryable only for this bounded immutable read.
/// The caller retains the original ProjectRevision and compares the first cursor.
async fn read_run_cursor(
    session: &dyn cell_project::ProjectSessionPort,
    context: &cell_storage::OperationContext,
) -> Result<Option<cell_project::ProjectEditCursor>, String> {
    for attempt in 0..=8 {
        context.check(0).map_err(|error| error.to_string())?;
        match session.author_cursor() {
            Ok(cursor) => return Ok(cursor),
            Err(error)
                if error.code() == cell_project::ProjectSessionErrorCode::Busy && attempt < 8 =>
            {
                crate::project_controller::yield_scene_batch().await;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    unreachable!("bounded cursor read always returns on its final attempt")
}
