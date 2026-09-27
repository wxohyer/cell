//! Window orchestration of the independent scene execution service.
use super::*;
use crate::scene_execution::*;
use cell_graphics::paint_image::ExternalImageId;
use cell_project::task_host::ProjectTaskHost;
use eui::Widget;
use eui_components::{ImageViewport, ImageViewportAction, ViewportIntent};
use math::Rect;

pub(super) struct SceneRunUi {
    pub session: SceneExecutionSession,
    pub view: crate::scene_execution_view::SceneExecutionView,
    tasks: ProjectTaskHost<(
        SceneRunId,
        Result<crate::project_controller::SceneExecutionReadStep, String>,
    )>,
    next_read: Option<crate::project_controller::SceneExecutionRead>,
    cancellation: Option<cell_storage::CancellationToken>,
    pub image: ExternalImageId,
    body: Option<WidgetId>,
    viewport: Option<WidgetId>,
    buttons: Option<[WidgetId; 3]>,
    retired_image: bool,
    previous_focus: Option<WidgetId>,
}
impl Default for SceneRunUi {
    fn default() -> Self {
        Self {
            session: Default::default(),
            view: Default::default(),
            tasks: Default::default(),
            next_read: None,
            cancellation: None,
            image: ExternalImageId::new(),
            body: None,
            viewport: None,
            buttons: None,
            retired_image: false,
            previous_focus: None,
        }
    }
}
impl Drop for SceneRunUi {
    fn drop(&mut self) {
        if let Some(token) = self.cancellation.take() {
            token.cancel();
        }
    }
}
impl SceneRunUi {
    pub fn active(&self) -> bool {
        self.body.is_some()
    }
    pub fn needs_frame(&self) -> bool {
        self.tasks.is_pending()
            || self.next_read.is_some()
            || self.session.state() == SceneExecutionState::Running
    }
}
struct RunBody {
    id: WidgetId,
    viewport: ImageViewport,
    message: String,
    lighting: String,
    bounds: Rect,
    dirty: bool,
}
impl Widget for RunBody {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(800., 600.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.viewport.layout(origin, size);
        self.dirty = true;
    }
    fn render(&self, r: &mut eui::Renderer) {
        r.render_widget(&self.viewport);
        if !self.lighting.is_empty() {
            r.draw_text(
                Vec2::new(self.bounds.min.x + 18., self.bounds.max.y - 26.),
                &self.lighting,
                math::Color32::from_rgb(150, 160, 173),
                12.,
                Some((self.bounds.width() - 36.).max(0.)),
            );
        }
        if !self.message.is_empty() {
            r.draw_text(
                self.bounds.min + Vec2::new(18., 18.),
                &self.message,
                math::Color32::from_rgb(240, 243, 248),
                14.,
                Some((self.bounds.width() - 36.).max(0.)),
            );
        }
    }
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        visit(&self.viewport);
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(&mut self.viewport);
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.viewport.is_dirty()
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.viewport.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
impl CellEditor {
    pub(super) fn sync_scene_run_toolbar(&mut self) -> bool {
        let visible = self.scene_run.active()
            || self
                .project_controller
                .active_document()
                .is_some_and(|(_, kind)| kind == crate::editor_registry::EditorKind::Scene);
        if visible == self.scene_run.buttons.is_some() {
            self.update_scene_run_buttons();
            return false;
        }
        if !visible {
            self.scene_run.buttons = None;
            self.with_workbench_mut(|w| w.set_title_action(None));
            return true;
        }
        let mut row = eui::WrapBox::new();
        row.set_spacing(Vec2::new(4., 0.));
        let run = eui_components::edit_toolbar_button("运行", "cell/actions/play");
        let pause = eui_components::edit_toolbar_button("暂停", "cell/actions/pause");
        let stop = eui_components::edit_toolbar_button("终止", "cell/actions/stop");
        self.scene_run.buttons = Some([run.id(), pause.id(), stop.id()]);
        row.push(run);
        row.push(pause);
        row.push(stop);
        self.with_workbench_mut(|w| w.set_title_action(Some(Box::new(row))));
        self.update_scene_run_buttons();
        true
    }
    fn update_scene_run_buttons(&mut self) {
        let Some(buttons) = self.scene_run.buttons else {
            return;
        };
        let state = self.scene_run.session.state();
        let active = self.scene_run.active();
        for (index, id) in buttons.into_iter().enumerate() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(button) = w.as_any_mut().downcast_mut::<eui::Button>() {
                        button.set_enabled(match index {
                            0 => {
                                !active
                                    || matches!(
                                        state,
                                        SceneExecutionState::Paused
                                            | SceneExecutionState::Failed
                                            | SceneExecutionState::Stopped
                                    )
                            }
                            1 => state == SceneExecutionState::Running,
                            _ => active,
                        });
                        if index == 0 {
                            button.set_label(if state == SceneExecutionState::Paused {
                                "继续"
                            } else {
                                "运行"
                            });
                        }
                    }
                });
        }
    }
    fn suspend_covered_overlays(&mut self, suspended: bool) {
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.application_layers,
            |w| {
                if let Some(host) = w.as_any_mut().downcast_mut::<eui::ApplicationLayerHost>() {
                    host.set_global_overlays_suspended(suspended);
                }
            },
        );
    }
    fn set_scene_run_message(&mut self, message: String) {
        if let Some(body) = self.scene_run.body {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(body, |w| {
                    if let Some(w) = w.as_any_mut().downcast_mut::<RunBody>() {
                        if w.message != message {
                            w.message = message;
                            w.dirty = true;
                        }
                    }
                });
        }
    }
    fn start_scene_run(&mut self) -> Result<(), String> {
        if self.scene_run.active() {
            if self.scene_run.session.state() == SceneExecutionState::Paused {
                self.scene_run
                    .session
                    .control(SceneExecutionControl::Resume)?;
                self.set_scene_run_message(String::new());
                return Ok(());
            }
            if matches!(
                self.scene_run.session.state(),
                SceneExecutionState::Failed | SceneExecutionState::Stopped
            ) {
                self.stop_scene_run();
            } else {
                return Ok(());
            }
        }
        if self.scene_run.tasks.is_pending() {
            return Err("上一轮运行资源正在结束，请稍后重试".into());
        }
        let source = self.project_controller.scene_execution_source()?;
        let observer = self
            .editor_documents
            .active_scene_observer()
            .ok_or("当前没有场景视图")?;
        self.scene_ui.cancel_for_execution();
        self.editor_documents.cancel_scene_gestures();
        self.editor_documents.suspend_gpu_preparation();
        self.asset_thumbnail_host.cancel_pending();
        self.project_controller.clear_model_preview();
        self.project_controller.clear_material_preview();
        self.project_controller.set_visible_images(&[]);
        self.project_controller.set_visible_asset_thumbnails(&[]);
        let ticket = self
            .scene_run
            .session
            .control(SceneExecutionControl::Start(SceneExecutionStart {
                source,
                observer,
                options: Default::default(),
            }))?
            .ok_or("场景启动未返回资源准备任务")?;
        let read = match self.project_controller.scene_execution_read(ticket.clone()) {
            Ok(read) => read,
            Err(error) => {
                let _ = self.scene_run.session.control(SceneExecutionControl::Stop);
                return Err(error);
            }
        };
        self.scene_run.cancellation = Some(ticket.context.cancellation.clone());
        // Drain an already-dispatched editor read before asking the same Session for runtime
        // resources. Starting immediately can collide with its read gate and poison the plan.
        self.project_controller
            .set_scene_payload_loading_suspended(true);
        self.scene_run.next_read = Some(read);
        self.suspend_covered_overlays(true);
        let mut viewport = ImageViewport::new(self.scene_run.image);
        viewport.set_alt("场景运行 · 拖动旋转 / 右键平移 / 滚轮缩放");
        let viewport_id = viewport.id();
        let id = WidgetId::new_v4();
        self.scene_run.previous_focus = self.declarative.runtime().scene().focused_widget();
        self.scene_run.body = Some(id);
        self.scene_run.viewport = Some(viewport_id);
        self.with_workbench_mut(|w| {
            w.set_exclusive_body(Some(Box::new(RunBody {
                id,
                viewport,
                message: "正在准备场景…".into(),
                lighting: String::new(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                dirty: true,
            })));
        });
        self.declarative.runtime_mut().focus_widget(viewport_id);
        Ok(())
    }
    pub(super) fn stop_scene_run(&mut self) {
        if let Some(token) = self.scene_run.cancellation.take() {
            token.cancel();
        }
        let _ = self.scene_run.session.control(SceneExecutionControl::Stop);
        self.scene_run.next_read = None;
        self.scene_run.view.clear();
        self.project_controller
            .set_scene_payload_loading_suspended(false);
        self.suspend_covered_overlays(false);
        self.scene_run.body = None;
        self.scene_run.viewport = None;
        self.scene_run.retired_image = true;
        self.with_workbench_mut(|w| {
            w.set_exclusive_body(None);
        });
        if let Some(id) = self.scene_run.previous_focus.take() {
            self.declarative.runtime_mut().focus_widget(id);
        }
        self.sync_scene_run_toolbar();
    }
    pub(super) fn update_scene_run(&mut self, dt: f32) {
        if let Some(result) = self.scene_run.tasks.poll() {
            match result {
                Ok((id, result)) => {
                    if self.scene_run.session.run_id() == Some(id) {
                        match result {
                            Ok(step) => {
                                let accepted = if self.scene_run.session.state()
                                    == SceneExecutionState::Preparing
                                {
                                    self.scene_run
                                        .session
                                        .complete_preparation(id, Ok(step.snapshot))
                                } else {
                                    self.scene_run.session.update_resources(step.snapshot)
                                };
                                match accepted {
                                    Ok(true) => {
                                        let message = if step.next.is_some() {
                                            if step.pending > 0 {
                                                format!("正在载入资源… 剩余 {}", step.pending)
                                            } else {
                                                "正在准备模型数据…".into()
                                            }
                                        } else if step.failed > 0 {
                                            format!(
                                                "{} 项资源无法载入，其余内容可继续播放",
                                                step.failed
                                            )
                                        } else {
                                            String::new()
                                        };
                                        self.scene_run.next_read = step.next;
                                        self.set_scene_run_message(message);
                                    }
                                    Ok(false) => {
                                        self.scene_run.next_read = step.next;
                                    }
                                    Err(error) => {
                                        if let Some(token) = self.scene_run.cancellation.take() {
                                            token.cancel();
                                        }
                                        self.scene_run.next_read = None;
                                        let _ = self
                                            .scene_run
                                            .session
                                            .control(SceneExecutionControl::Stop);
                                        self.scene_run.view.clear();
                                        self.set_scene_run_message(error);
                                    }
                                }
                            }
                            Err(error) => {
                                if self.scene_run.session.state() == SceneExecutionState::Preparing
                                {
                                    let _ = self
                                        .scene_run
                                        .session
                                        .complete_preparation(id, Err(error.clone()));
                                } else {
                                    let _ =
                                        self.scene_run.session.control(SceneExecutionControl::Stop);
                                    self.scene_run.view.clear();
                                }
                                if let Some(token) = self.scene_run.cancellation.take() {
                                    token.cancel();
                                }
                                self.scene_run.next_read = None;
                                self.set_scene_run_message(error);
                            }
                        }
                    }
                }
                Err(error) => {
                    let _ = self.scene_run.session.control(SceneExecutionControl::Stop);
                    self.set_scene_run_message(format!("场景准备失败：{error}"));
                }
            }
        }
        if !self.scene_run.tasks.is_pending()
            && self.scene_run.active()
            && !self.project_controller.scene_execution_read_gate_busy()
        {
            if let (Some(read), Some(id)) = (
                self.scene_run.next_read.take(),
                self.scene_run.session.run_id(),
            ) {
                if let Err(error) = self
                    .scene_run
                    .tasks
                    .dispatch(move || async move { (id, read.step().await) })
                {
                    self.set_scene_run_message(error.to_string());
                }
            }
        }
        if self.scene_run.active() {
            if let Err(error) = self.scene_run.session.advance(f64::from(dt)) {
                let _ = self.scene_run.session.control(SceneExecutionControl::Pause);
                self.set_scene_run_message(error);
            }
        }
    }
    pub(super) fn scene_run_frame(&mut self, frame: &UiFrame, size: Vec2) -> Option<FrameOutput> {
        let mut consumed = self.scene_run.active();
        for action in &frame.actions {
            if action.kind == UiActionKind::Activated {
                if let Some(buttons) = self.scene_run.buttons {
                    let result = if action.source == buttons[0] {
                        consumed = true;
                        Some(self.start_scene_run())
                    } else if action.source == buttons[1] && self.scene_run.active() {
                        consumed = true;
                        Some(
                            self.scene_run
                                .session
                                .control(SceneExecutionControl::Pause)
                                .map(|_| ()),
                        )
                    } else if action.source == buttons[2] && self.scene_run.active() {
                        consumed = true;
                        self.stop_scene_run();
                        Some(Ok(()))
                    } else {
                        None
                    };
                    if let Some(Err(error)) = result {
                        if self.scene_run.active() {
                            self.set_scene_run_message(error);
                        } else {
                            self.set_scene_preview_error(Some(error));
                        }
                    }
                }
            }
            if let Some(id) = self.scene_run.viewport {
                if let Some(nav) = ImageViewportAction::from_ui(action, id) {
                    let result = match nav.intent() {
                        ViewportIntent::Orbit(d) => self.scene_run.session.observer.rotate(d),
                        ViewportIntent::Pan(d) => {
                            let viewport_size = self
                                .declarative
                                .runtime()
                                .scene()
                                .with_widget(id, |w| w.bounds().size())
                                .unwrap_or(size);
                            self.scene_run.session.observer.pan(d, viewport_size)
                        }
                        ViewportIntent::Zoom(d) => self.scene_run.session.observer.zoom(d.y),
                        _ => Ok(()),
                    };
                    if let Err(error) = result {
                        self.set_scene_run_message(error.to_string());
                    }
                }
            }
        }
        self.update_scene_run_buttons();
        consumed.then(|| FrameOutput::new(self.declarative.runtime_mut().render(size), true))
    }
    pub(super) fn encode_scene_run(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) -> bool {
        if self.scene_run.retired_image {
            frame.images.unregister(self.scene_run.image);
            self.scene_run.retired_image = false;
        }
        if !self.scene_run.active() {
            return false;
        }
        let bounds = self
            .scene_run
            .body
            .and_then(|id| {
                self.declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |w| w.bounds())
            })
            .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        if let Err(error) =
            self.scene_run
                .view
                .encode(frame, self.scene_run.image, bounds, &self.scene_run.session)
        {
            if self.scene_run.session.state() == SceneExecutionState::Running {
                let _ = self.scene_run.session.control(SceneExecutionControl::Pause);
            }
            self.set_scene_run_message(error);
        }
        let mut lighting = self
            .scene_run
            .view
            .lighting_diagnostic()
            .unwrap_or("场景灯光")
            .to_owned();
        use render::three_d::DirectionalShadowStatus as Shadow;
        match self.scene_run.view.shadow_status() {
            Some(Shadow::Active { .. }) => lighting.push_str(" · 方向光阴影"),
            Some(Shadow::NoDirectionalLight) => lighting.push_str(" · 无可用方向光阴影"),
            Some(Shadow::Budget | Shadow::DeviceLimits | Shadow::BoundsBudget) => {
                lighting.push_str(" · 阴影已降级")
            }
            _ => {}
        }
        if let Some(body) = self.scene_run.body {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(body, |widget| {
                    if let Some(body) = widget.as_any_mut().downcast_mut::<RunBody>() {
                        if body.lighting != lighting {
                            body.lighting = lighting;
                            body.dirty = true;
                        }
                    }
                });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn runtime_read_waits_for_cancelled_editor_read_receipt_before_dispatch() {
        use crate::{command::ProjectSelection, project_controller::ProjectAssetTemplate};
        use std::time::{Duration, Instant};

        fn settle(app: &mut CellEditor, initial: ProjectControllerOutcome) {
            assert!(initial.error_code.is_none(), "{initial:?}");
            app.apply_project_outcome(initial);
            let deadline = Instant::now() + Duration::from_secs(10);
            while app.project_controller.scene_execution_read_gate_busy() {
                if let Some(outcome) = app.project_controller.poll_async() {
                    assert!(outcome.error_code.is_none(), "{outcome:?}");
                    app.apply_project_outcome(outcome);
                } else {
                    std::thread::yield_now();
                }
                assert!(Instant::now() < deadline, "fixture reads did not settle");
            }
        }

        let temporary = tempfile::tempdir().unwrap();
        let mut app = CellEditor::new();
        app.project_controller
            .set_user_state_root_for_test(temporary.path().join("user-state"));
        let outcome = app
            .project_controller
            .create_project(ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("runtime-read-gate.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
        settle(&mut app, outcome);
        let outcome = app
            .project_controller
            .create_asset(None, ProjectAssetTemplate::Scene);
        settle(&mut app, outcome);
        let scene = app
            .project_controller
            .document_catalog()
            .unwrap()
            .into_iter()
            .find(|(_, _, kind)| *kind == crate::editor_registry::EditorKind::Scene)
            .unwrap()
            .0;
        let project = app.project_controller.current_project_id().unwrap();
        let outcome = app.project_controller.open_document(project, scene);
        settle(&mut app, outcome);
        let outcome = app.project_controller.handle(
            "project",
            ProjectExplorerAction::ImportFiles {
                destination_key: project.to_string(),
                files: vec![eui_components::ProjectExplorerImportFile {
                    name: "queued.png".into(),
                    bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
                }],
            },
        );
        settle(&mut app, outcome);
        let image = app
            .project_controller
            .current_catalog_for_test()
            .unwrap()
            .assets
            .values()
            .find(|record| record.path.as_str().ends_with("queued.png"))
            .unwrap()
            .id;
        assert!(app.editor_documents.active_scene_observer().is_some());
        assert!(app.project_controller.image_preview(image).is_none());
        let source = app.project_controller.scene_snapshot().unwrap();
        let author = (
            source.project_revision,
            source.author_revision,
            source.author_dirty,
        );
        let history = app.project_controller.history_state_for_test();

        // A real read owns its lane until its receipt is consumed, even if the tiny PNG's
        // worker finishes quickly. No artificial gate flag or timing-dependent IO delay.
        assert!(app.project_controller.set_visible_images(&[image]));
        assert!(app.project_controller.scene_execution_read_gate_busy());
        app.start_scene_run().unwrap();
        assert!(app.scene_run.active());
        assert_eq!(
            app.scene_run.session.state(),
            SceneExecutionState::Preparing
        );
        assert!(app.scene_run.next_read.is_some());
        assert!(
            !app.scene_run.tasks.is_pending(),
            "Start must not dispatch beside the old read"
        );
        for _ in 0..3 {
            app.update_scene_run(0.);
            assert!(app.project_controller.scene_execution_read_gate_busy());
            assert!(!app.scene_run.tasks.is_pending());
            assert!(app.scene_run.next_read.is_some());
        }

        let deadline = Instant::now() + Duration::from_secs(10);
        while app.project_controller.scene_execution_read_gate_busy() {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            } else {
                std::thread::yield_now();
            }
            assert!(
                Instant::now() < deadline,
                "cancelled editor read receipt did not drain"
            );
        }
        app.update_scene_run(0.);
        assert!(
            app.scene_run.tasks.is_pending(),
            "runtime begins only after the old lane retires"
        );
        assert!(app.scene_run.next_read.is_none());
        while app.scene_run.session.state() == SceneExecutionState::Preparing {
            app.update_scene_run(0.);
            assert!(
                Instant::now() < deadline,
                "runtime preparation did not complete"
            );
            std::thread::yield_now();
        }
        assert_eq!(
            app.scene_run.session.state(),
            SceneExecutionState::Running,
            "{:?}",
            app.scene_run.session.error()
        );
        let source = app.project_controller.scene_snapshot().unwrap();
        assert_eq!(
            (
                source.project_revision,
                source.author_revision,
                source.author_dirty
            ),
            author
        );
        assert_eq!(app.project_controller.history_state_for_test(), history);
        app.stop_scene_run();
    }

    fn mount_test_body(app: &mut CellEditor) -> WidgetId {
        let viewport = ImageViewport::new(app.scene_run.image);
        let id = WidgetId::new_v4();
        app.scene_run.body = Some(id);
        app.scene_run.viewport = Some(viewport.id());
        app.with_workbench_mut(|w| {
            w.set_exclusive_body(Some(Box::new(RunBody {
                id,
                viewport,
                message: "准备中".into(),
                lighting: String::new(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                dirty: true,
            })));
        });
        app.sync_scene_run_toolbar();
        id
    }
    #[test]
    fn run_toolbar_survives_native_menu_removal_and_covered_editor_commands_are_disabled() {
        let mut app = CellEditor::new();
        app.with_workbench_mut(|w| w.set_title_bar_menu(None));
        app.sync_scene_run_toolbar();
        assert!(app.scene_run.buttons.is_none());
        let body = mount_test_body(&mut app);
        let mut input = input::UiInputCollector::default();
        let frame = app.update(
            &input.next_frame_with_delta(None, 0.016),
            Vec2::new(1200., 800.),
        );
        app.process_frame(frame, Vec2::new(1200., 800.));
        assert!(!app.editor_area_visible());
        assert!(!app.execute_command_id("file.save"));
        assert!(!app.execute_command_id("edit.undo"));
        let (title, has_toolbar) = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| {
                let w = w.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    w.region_bounds(WorkbenchRegion::TitleBar),
                    w.title_bar().trailing().is_some(),
                )
            })
            .unwrap();
        assert!(has_toolbar);
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(body, |w| w.bounds())
            .unwrap();
        assert_eq!(bounds.min.y, title.max.y);
        assert_eq!(bounds.max, Vec2::new(1200., 800.));
        let [run, pause, stop] = app.scene_run.buttons.unwrap();
        assert!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(run, |w| w
                    .as_any()
                    .downcast_ref::<eui::Button>()
                    .unwrap()
                    .is_enabled())
                .unwrap()
        );
        assert!(
            !app.declarative
                .runtime()
                .scene()
                .with_widget(pause, |w| w
                    .as_any()
                    .downcast_ref::<eui::Button>()
                    .unwrap()
                    .is_enabled())
                .unwrap()
        );
        assert!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(stop, |w| w
                    .as_any()
                    .downcast_ref::<eui::Button>()
                    .unwrap()
                    .is_enabled())
                .unwrap()
        );
    }
    #[test]
    fn stop_cancels_running_resource_chain_and_restores_same_workbench_state() {
        let mut app = CellEditor::new();
        let before = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| {
                w.as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state()
                    .clone()
            })
            .unwrap();
        let token = cell_storage::CancellationToken::default();
        app.scene_run.cancellation = Some(token.clone());
        mount_test_body(&mut app);
        app.stop_scene_run();
        assert!(token.is_cancelled());
        assert!(!app.scene_run.active());
        assert!(app.scene_run.retired_image);
        let after = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| {
                let w = w.as_any().downcast_ref::<Workbench>().unwrap();
                assert!(!w.has_exclusive_body());
                w.layout_state().clone()
            })
            .unwrap();
        assert_eq!(before, after);
    }
}
