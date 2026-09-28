//! Device-independent control intents for the frozen application run.
use super::*;
pub(super) use crate::application_run_control::AuthorStartGate;
use crate::application_run_control::{LiveApplicationUi, PreparingRun};

use cell_runtime::RunState;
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
        });
        let specs = ::blueprint::builtin_operation_specs()
            .into_iter()
            .filter(|spec| {
                matches!(
                    spec.operation,
                    ::blueprint::HostOperation::UiCreate
                        | ::blueprint::HostOperation::UiMount
                        | ::blueprint::HostOperation::UiClose
                        | ::blueprint::HostOperation::UiGetText
                        | ::blueprint::HostOperation::UiSetText
                        | ::blueprint::HostOperation::UiGetValue
                        | ::blueprint::HostOperation::UiSetValue
                        | ::blueprint::HostOperation::UiSetVisible
                        | ::blueprint::HostOperation::UiSetEnabled
                        | ::blueprint::HostOperation::UiFocus
                        | ::blueprint::HostOperation::RuntimeLog
                )
            })
            .collect::<Vec<_>>();
        let result = self.application_run_ui.tasks.dispatch(move || async move {
            let result = async {
                let input = crate::run_input::resolve_main(
                    session.as_ref(),
                    revision,
                    crate::run_input::RunReadPolicy::ConfirmedAuthor,
                    Default::default(),
                    context.clone(),
                )
                .await
                .map_err(|error| error.to_string())?;
                context.check(0).map_err(|error| error.to_string())?;
                let prepared = crate::run_compile::prepare_run(Arc::new(input), &specs)?;
                context.check(0).map_err(|error| error.to_string())?;
                Ok(Arc::new(prepared))
            }
            .await;
            (sequence, result)
        });
        if let Err(error) = result {
            self.application_run_ui.preparing = None;
            return Err(error.to_string());
        }
        self.application_run_ui.status = "正在冻结主入口与依赖…".into();
        Ok(())
    }
    pub(super) fn pause_application_run(&mut self) -> Result<(), String> {
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("项目尚未完成运行准备")?;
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
        if let Some(preparing) = self.application_run_ui.preparing.take() {
            preparing.token.cancel();
        }
        if let Some(mut live) = self.application_run_ui.shared.borrow_mut().take() {
            live.run.stop(&mut live.host);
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
                        } else if let Err(error) =
                            self.install_application_run(input, preparing.session_generation)
                        {
                            self.application_run_ui.status = format!("项目运行准备失败：{error}");
                        }
                    }
                    Err(error) => {
                        self.application_run_ui.status = format!("项目运行准备失败：{error}")
                    }
                }
            }
        }
        let source = self.project_controller.application_run_source();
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
                live.host.pump(live.run.session_mut());
                let dt = Duration::try_from_secs_f32(delta.max(0.)).unwrap_or(Duration::ZERO);
                if let Err(error) = live.run.tick(dt, &mut live.host) {
                    self.application_run_ui.status = format!("项目运行失败：{error}");
                    live.run.stop(&mut live.host);
                }
                live.host.pump(live.run.session_mut());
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
        }
        drop(shared);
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
        let mut host = crate::runtime_ui_host::RuntimeUiHost::new(
            input.clone(),
            Arc::new(registry),
            self.declarative.runtime().scene().font_atlas(),
            self.declarative.runtime().scene().image_atlas(),
            self.declarative.theme(),
        );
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
        let mut run = crate::application_run::ApplicationRun::start(input, &mut host)?;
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
                    eui_components::WorkbenchView::new(RUN_VIEW, "项目运行", surface)
                        .closable(false),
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
