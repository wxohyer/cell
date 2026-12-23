//! PlayerShell 对 EuiApplication 窗口事件、帧更新与绘制接口的实现。

use super::*;

impl EuiApplication for PlayerShell {
    fn gpu_requirements() -> render::core::device_profile::GpuRequirements {
        render::core::device_profile::GpuRequirements {
            preferred_compute_storage_buffers: 8,
            ..Default::default()
        }
    }

    fn optional_gpu_features() -> wgpu::Features {
        render::fire_preview::OPTIONAL_FEATURES
    }

    fn init() -> Self {
        let text = Text::new(
            "Cell\n\n从“文件 → 打开”选择已发布的 .cellapp 项目。",
            TextStyle::default(),
        );
        let status = text.id();
        #[cfg(not(target_arch = "wasm32"))]
        let loading_wake = Arc::new(Mutex::new(None));
        #[cfg(not(target_arch = "wasm32"))]
        let loading = crate::loading::LoadingController::new(
            |job| {
                let open_metrics =
                    log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
                        .then(Instant::now);
                if log::log_enabled!(target: "cell_load_metrics", log::Level::Debug) {
                    log::debug!(target: "cell_load_metrics", "event=package_open_start generation={} thread={:?}", job.generation, std::thread::current().id());
                }
                let opened = package::open_file_with_context(
                    &job.path,
                    &job.profile,
                    &capabilities(),
                    job.context.clone(),
                );
                if let Some(started) = open_metrics
                    && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
                {
                    log::debug!(target: "cell_load_metrics", "event=package_open_complete generation={} elapsed_us={} ok={}", job.generation, started.elapsed().as_micros(), opened.is_ok());
                }
                let package = opened?;
                let cpu_metrics = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
                    .then(Instant::now);
                let prepared = pollster::block_on(package.into_cpu_candidate(job.context));
                if let Some(started) = cpu_metrics
                    && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
                {
                    log::debug!(target: "cell_load_metrics", "event=worker_cpu_complete generation={} elapsed_us={} ok={}", job.generation, started.elapsed().as_micros(), prepared.is_ok());
                }
                Ok((job.path, prepared?))
            },
            loading_wake.clone(),
        );
        let mut app = Self {
            diagnostics: DiagnosticFeedback::default(),
            runtime: UiRuntime::new(UiScene::with_shared_resources(
                text,
                FontAtlas::default_shared(),
                UiTextureAtlas::default_shared(),
            )),
            status,
            run: None,
            host: None,
            frame_driver: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            profile: String::new(),
            error: None,
            scene_view: Default::default(),
            navigation: Default::default(),
            image: Default::default(),
            size: Vec2::ZERO,
            waker: None,
            #[cfg(not(target_arch = "wasm32"))]
            host_window: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            pending_open_dialog: None,
            outputs: vec![],
            focused_region: None,
            last_window_focus: None,
            last_ui_mesh: None,
            composition: Default::default(),
            screen_output_epoch: Some(0),
            #[cfg(not(target_arch = "wasm32"))]
            loading,
            #[cfg(not(target_arch = "wasm32"))]
            loading_wake,
            #[cfg(not(target_arch = "wasm32"))]
            preparing: None,
            loading_pending: false,
            font_status_recovery: false,
            #[cfg(target_arch = "wasm32")]
            web_generation: 0,
            #[cfg(target_arch = "wasm32")]
            audio: cell_player::audio_device::AudioDevice::shared(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let initial = INITIAL.with(|slot| slot.borrow_mut().take());
            if let Some((path, profile)) = initial {
                app.profile = profile;
                if let Some(path) = path {
                    if let Err(error) = app.open(&path) {
                        app.fail(error);
                    }
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        crate::web::attach_audio(app.audio.clone());
        app
    }
    fn accessibility_tree(&self) -> Option<eui::SemanticsNode> {
        if self.error.is_none() {
            if let Some(host) = &self.host {
                let entries = host.renderables();
                let layout = region_layout(
                    self.size,
                    &entries
                        .iter()
                        .map(|entry| entry.region.clone())
                        .collect::<Vec<_>>(),
                );
                let regions = entries
                    .iter()
                    .filter_map(|entry| {
                        layout
                            .get(&entry.region)
                            .copied()
                            .map(|bounds| (entry.owner, bounds))
                    })
                    .collect::<Vec<_>>();
                if let Some(mut tree) = host.semantics_tree_in_regions(&regions) {
                    if let Some(alert) = self.diagnostic_semantics() {
                        if tree.find(alert.id).is_none() {
                            tree.children.push(alert);
                        }
                    }
                    return Some(tree);
                }
            }
        }
        self.diagnostic_semantics()
            .or_else(|| self.runtime.scene().semantics_tree())
    }
    fn accessibility_update_hint(&self) -> Option<bool> {
        // D1 only caches paint. Semantic-only changes still require the original complete AX refresh.
        Some(true)
    }
    fn perform_accessibility_action_after_input(
        &mut self,
        request: eui::SemanticsActionRequest,
        event_count: usize,
    ) {
        if self.run.is_some() || self.host.is_some() {
            if self.error.is_some()
                || self
                    .run
                    .as_ref()
                    .is_none_or(|run| run.observe().state != cell_runtime::RunState::Running)
            {
                return;
            }
            if let Some(host) = &mut self.host {
                if let Err(error) =
                    host.queue_accessibility_action_after_input(request, event_count)
                {
                    if !matches!(
                        error,
                        cell_player::ui::host::RuntimeUiHostError::InvalidHandle
                            | cell_player::ui::host::RuntimeUiHostError::NotReady
                            | cell_player::ui::host::RuntimeUiHostError::Paused
                    ) {
                        eprintln!("Cell accessibility request rejected: {error}");
                    }
                }
            }
            // A rejected live-runtime action must never target the static shell.
            return;
        }
        self.runtime
            .perform_semantics_action_after_input(request, event_count);
    }
    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }
    fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        if let Some(host) = &mut self.host {
            host.set_runtime_progress_waker(Some(wake.clone()));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            *self.loading_wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake.clone());
        }
        #[cfg(target_arch = "wasm32")]
        crate::web::set_host_waker(wake.clone());
        self.waker = Some(wake);
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn attach_host_window(&mut self, window: eui_winit::NativeHostWindow) {
        self.host_window = window;
    }
    fn ui_preparation_failed(&mut self, error: eui::FontLoadError) {
        self.fail(format!("字体准备失败：{error}"));
        self.runtime.retire_display_input();
        // Stop retired all old Run input. Only CPU glyph coordinates reset here;
        // the Host retains its old GPU atlas/mesh until this complete shell replaces it.
        self.runtime.font_atlas().borrow_mut().trim_glyph_cache();
        self.font_status_recovery = true;
    }
    fn ui_preparation_recovery_frame(&mut self, size: Vec2) -> Option<FrameOutput> {
        if !std::mem::take(&mut self.font_status_recovery) {
            return None;
        }
        Some(FrameOutput::new(self.runtime.render(size), true))
    }
    fn suspended_ui_window_focus(&mut self, focused: bool) {
        self.last_window_focus = Some(focused);
        self.runtime
            .scene_mut()
            .observe_suspended_window_focus(focused);
    }
    fn service_host_work(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        let dialog_changed = self.poll_open_dialog();
        #[cfg(target_arch = "wasm32")]
        let dialog_changed = self.poll_web_commands();
        if self.loading_pending {
            return true;
        }
        // A genuine standalone host notification is a new finite work turn.
        // Controls/services inside an ordinary UI frame share its exact epoch.
        let standalone = !self.frame_driver.in_frame();
        if standalone {
            self.frame_driver.begin_frame();
        }
        let changed = self.advance(Duration::ZERO, false);
        if standalone {
            self.frame_driver.end_frame();
        }
        changed || dialog_changed
    }
    fn update(&mut self, input: &input::UiInputFrame, size: Vec2) -> UiFrame {
        self.size = size;
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_loading();
        #[cfg(target_arch = "wasm32")]
        self.poll_web_commands();
        self.frame_driver.begin_frame();
        let delta = Duration::from_secs_f32(input.delta_seconds().clamp(0., 0.25));
        let output_count = self.outputs.len();
        self.outputs
            .retain(|(_, deadline)| *deadline > Instant::now());
        if self.outputs.len() != output_count {
            self.screen_output_epoch = self
                .screen_output_epoch
                .and_then(|epoch| epoch.checked_add(1));
        }
        self.advance(delta, true);
        let mut ui_frames = Vec::new();
        let mut world_platform = None;
        let mut ui_error = None;
        let mut recover_input = false;
        if self.error.is_none() {
            if let (Some(run), Some(host)) = (&mut self.run, &mut self.host) {
                let entries = host.renderables();
                let regions = region_layout(
                    size,
                    &entries
                        .iter()
                        .map(|entry| entry.region.clone())
                        .collect::<Vec<_>>(),
                );
                if self
                    .focused_region
                    .as_ref()
                    .is_none_or(|name| !regions.contains_key(name))
                    && !self.navigation.focused()
                {
                    self.focused_region = regions
                        .contains_key("main")
                        .then(|| "main".into())
                        .or_else(|| regions.keys().next().cloned());
                }
                for intent in host.take_focus_intents() {
                    if let Ok(Some((region, _))) = host.owner_region(intent.owner) {
                        self.focused_region = Some(region);
                    }
                }
                let running = run.observe().state == cell_runtime::RunState::Running;
                self.navigation.synchronize(host, running);
                let mut input_regions = Vec::new();
                for entry in &entries {
                    let Some(bounds) = regions.get(&entry.region).copied() else {
                        continue;
                    };
                    if let Err(error) = host.set_region_size(&entry.region, bounds.size()) {
                        ui_error = Some(error.to_string());
                        break;
                    }
                    input_regions.push((
                        entry.owner,
                        bounds,
                        self.focused_region.as_deref() == Some(&entry.region),
                    ));
                }
                if ui_error.is_none() {
                    let update = if running {
                        let navigation = &mut self.navigation;
                        let bounds = Rect::from_min_max(Vec2::ZERO, size);
                        let (session, blueprint_input) = run.blueprint_input_parts();
                        host.update_application_input_frame(
                            session,
                            &input_regions,
                            input,
                            blueprint_input,
                            bounds,
                            |step| {
                                let mut consumed = false;
                                let mut blur_ui = false;
                                // AX and prior UI events at this exact index may
                                // have acquired keyboard ownership. Retire the
                                // old camera capture before any following move;
                                // a fresh legal background Down can then acquire
                                // it again through the shared adapter.
                                navigation.synchronize_input_gate(
                                    step.window_focused,
                                    step.ui_keyboard_blocked,
                                );
                                for event in step.events {
                                    let blocked = match event {
                                        eui::UiEventKind::Pointer(_) => {
                                            step.ui_pointer_blocked || step.ui_pointer_captured
                                        }
                                        eui::UiEventKind::Wheel(_) => {
                                            step.ui_wheel_blocked || step.ui_pointer_captured
                                        }
                                        _ => step.ui_keyboard_blocked,
                                    };
                                    let (taken, blur) = navigation.event(
                                        event,
                                        bounds,
                                        step.window_focused,
                                        blocked,
                                    );
                                    consumed |= taken;
                                    blur_ui |= blur;
                                }
                                cell_player::ui::host::RuntimeUiInputDisposition {
                                    consumed,
                                    blur_ui,
                                    suppress_pointer_idle: navigation.capturing(),
                                }
                            },
                        )
                        .map(|batch| {
                            self.focused_region = batch.focused.and_then(|owner| {
                                entries
                                    .iter()
                                    .find(|entry| entry.owner == owner)
                                    .map(|entry| entry.region.clone())
                            });
                            batch.frames
                        })
                    } else {
                        run.blueprint_input_parts().1.retire();
                        // Paused presentation must still retire real OS focus
                        // loss in the shared Host, without dispatching business
                        // input or advancing a canonical UI/VM batch.
                        host.synchronize_gate(run.observe().state)
                            .and_then(|()| host.observe_inactive_window_focus(input))
                            .and_then(|()| {
                                input_regions
                                    .iter()
                                    .map(|(owner, bounds, _)| {
                                        host.arrange(*owner, bounds.size())
                                            .map(|frame| (*owner, frame))
                                    })
                                    .collect()
                            })
                    };
                    // The observer can only enqueue intents for the exact active
                    // lease sampled above. UI events enter RunSession, not a new
                    // scene installation, during this single canonical batch.
                    if update.is_ok() {
                        if let Err(error) = host
                            .scene_host
                            .camera_navigation(self.navigation.take_intents())
                        {
                            ui_error = Some(error.to_string());
                        }
                    } else {
                        self.navigation.clear();
                        host.scene_host.cancel_camera_navigation();
                    }
                    match update {
                        Ok(results) => {
                            for (owner, mut result) in results {
                                if host.world_ui_size(owner).is_some() {
                                    if host.world_input().focused() == Some(owner) {
                                        result.frame.ime_position = result
                                            .frame
                                            .ime_position
                                            .and_then(|p| host.world_ui_caret(owner, p));
                                        world_platform = Some(result.frame);
                                    }
                                    continue;
                                }
                                let Some((_, bounds, _)) = input_regions
                                    .iter()
                                    .find(|(candidate, _, _)| *candidate == owner)
                                else {
                                    continue;
                                };
                                if let Some(position) = &mut result.frame.ime_position {
                                    *position += bounds.min;
                                }
                                ui_frames.push(composition::RegionPart {
                                    identity: entries
                                        .iter()
                                        .find(|entry| entry.owner == owner)
                                        .cloned(),
                                    bounds: *bounds,
                                    frame: result.frame,
                                });
                            }
                        }
                        Err(
                            cell_player::ui::host::RuntimeUiHostError::Paused
                            | cell_player::ui::host::RuntimeUiHostError::InvalidHandle
                            | cell_player::ui::host::RuntimeUiHostError::NotReady,
                        ) => {
                            recover_input = true;
                        }
                        Err(error) => {
                            ui_error = Some(error.to_string());
                        }
                    }
                }
            }
        }
        if let Some(error) = ui_error {
            self.fail(error);
        }
        let mut frame = if recover_input && self.last_ui_mesh.is_some() {
            self.composition.clear_regions();
            let mut frame = UiFrame::default();
            frame.mesh = self.last_ui_mesh.as_ref().unwrap().clone();
            frame
        } else if ui_frames.is_empty() {
            self.composition.clear_regions();
            self.last_ui_mesh = None;
            if self.run.is_some() {
                // Live project input has already passed the sole canonical
                // arbitration batch, including scenes with no UI documents.
                self.runtime
                    .update_with_input(size, &input::UiInputFrame::default())
            } else {
                self.runtime.update_with_input(size, input)
            }
        } else {
            let font = self.runtime.font_atlas();
            let images = self.runtime.image_atlas();
            let mut font = font.borrow_mut();
            let images = images.borrow();
            let combined = self.composition.regions(
                ui_frames,
                self.run.as_ref().map(|run| run.session().run_id()),
                size,
                self.runtime.scene().scale_factor(),
                &mut font,
                &images,
            );
            self.last_ui_mesh = Some(combined.mesh.clone());
            combined
        };
        if let Some(mut platform) = world_platform {
            frame.ime_position = platform.ime_position;
            frame.cursor_icon = platform.cursor_icon.or(frame.cursor_icon);
            frame.clipboard_text = platform.clipboard_text.or(frame.clipboard_text);
            frame
                .clipboard_requests
                .append(&mut platform.clipboard_requests);
            frame
                .clipboard_reports
                .append(&mut platform.clipboard_reports);
            frame.animations_active |= platform.animations_active;
        }
        self.frame_driver.end_frame();
        let scene = if self.error.is_none() {
            self.host.as_ref().and_then(|host| {
                let owner = host.scene_host.active_scene()?;
                let source = host.scene_host.render_source(owner).ok()?;
                cell_player::scene::execution::SceneRenderSource::render_snapshot(&source)
                    .map(|_| owner)
            })
        } else {
            None
        };
        let frame = self.compose(frame, scene);
        let frame = self.composition.finish(frame);
        // Record only after this frame's ordered Running dispatch. Reading a
        // batch tail before that would move a later focus loss ahead of input.
        if let Some(focused) = input.events().iter().rev().find_map(|event| {
            if let input::UiInputEventKind::WindowFocus(focused) = &event.kind {
                Some(*focused)
            } else {
                None
            }
        }) {
            self.last_window_focus = Some(focused);
        }
        if eui::input_diagnostics::enabled() {
            eui::input_diagnostics::emit(
                "native_projection",
                format_args!(
                    "run_state={:?} input_focus={:?} loading={} mesh_changed={} claim=projection_not_business_value",
                    self.run.as_ref().map(|run| run.observe().state),
                    self.last_window_focus,
                    self.loading_pending,
                    frame.mesh_changed
                ),
            );
            if let Some(host) = &self.host {
                for entry in host.renderables().iter().take(64) {
                    if let Ok(driver) = host.driver(entry.owner) {
                        eui::input_diagnostics::emit(
                            "ui_projection",
                            format_args!(
                                "owner={:?} paint_revision={}",
                                entry.owner,
                                driver.paint_revision()
                            ),
                        );
                    }
                }
                if let Some(owner) = host.scene_host.active_scene()
                    && let Ok(source) = host.scene_host.render_source(owner)
                    && let Some(snapshot) =
                        cell_player::scene::execution::SceneRenderSource::render_snapshot(&source)
                {
                    eui::input_diagnostics::emit(
                        "scene_projection",
                        format_args!(
                            "owner={owner:?} run={:?} sample_epoch={}",
                            snapshot.run, snapshot.sample_epoch
                        ),
                    );
                }
            }
        }
        frame
    }
    fn process_frame(&mut self, frame: UiFrame, _: Vec2) -> FrameOutput {
        FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
    }
    fn retire_external_images(
        &mut self,
        images: &mut render::ui::external_image::ExternalImageRegistry,
    ) {
        self.image.drain(|id| {
            drop(images.unregister(id));
        });
    }
    fn gpu_ui_surface_plans(&self, plans: &mut Vec<eui::UiSurfacePlan>) {
        if let Some(host) = &self.host {
            host.export_gpu_plans(plans);
        }
    }
    fn invalidate_detached_ui_surface_residency(&mut self) {
        if let Some(host) = &mut self.host {
            host.invalidate_gpu_surface_residency();
        }
    }
    fn gpu_ui_surface_ready(
        &mut self,
        image: eui::ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        self.host
            .as_mut()
            .is_some_and(|host| host.accept_gpu_surface(image, generation, ready))
    }
    fn gpu_frame_presented(&mut self) {
        if let Some(host) = &mut self.host {
            host.world_input()
                .publish(self.scene_view.world_view_presented());
        }
    }
    fn encode_gpu_frame_after_ui_surfaces(&mut self, post: &mut eui_winit::UiSurfaceGpuFrame<'_>) {
        if self.error.is_some() {
            return;
        }
        let Some(host) = &self.host else { return };
        let Some(owner) = host.scene_host.active_scene() else {
            let frame = &mut post.frame;
            self.scene_view.clear();
            drop(frame.images.unregister(self.image.id()));
            self.image.observe_registered(false);
            return;
        };
        let source = match host.scene_host.render_source(owner) {
            Ok(source) => source,
            Err(error) => {
                self.fail(error.to_string());
                return;
            }
        };
        if let Some(snapshot) =
            cell_player::scene::execution::SceneRenderSource::render_snapshot(&source)
        {
            match cell_player::scene::camera::RunCameraPlan::from_source(
                &snapshot.source.scene,
                snapshot.projection,
                None,
            ) {
                Ok(plan) => self.scene_view.set_camera_plan(plan),
                Err(error) => {
                    self.fail(error);
                    return;
                }
            }
        }
        let textures = match cell_player::scene::execution_view::resolve_world_textures(
            post,
            host.world_ui_outputs(owner),
        ) {
            Ok(t) => t,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let frame = &mut post.frame;
        let result = self.scene_view.encode_with_world_ui(
            frame,
            self.image.id(),
            Rect::from_min_max(Vec2::ZERO, self.size),
            &source,
            render::three_d::OrbitCamera::default(),
            &textures,
        );
        // A target may have been registered before a later encoder step failed.
        // Record that fact before fail->stop, including a deferred/failed frame.
        let registered = frame.images.get(self.image.id()).is_some();
        self.image.observe_registered(registered);
        if let Err(error) = result {
            self.fail(error);
        }
    }
    fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        eui_winit::FrameDemand {
            cpu_preparation_pending: self.scene_view.cpu_preparation_pending(),
            budget_deferred: self.scene_view.budget_deferred(),
            ..Default::default()
        }
    }
    fn needs_continuous_redraw(&self) -> bool {
        self.loading_pending
            || (self.error.is_none() && self.scene_view.fire_needs_redraw())
            || !self.outputs.is_empty()
            || self
                .run
                .as_ref()
                .is_some_and(|run| run.observe().state == cell_runtime::RunState::Running)
    }
    fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        if self
            .run
            .as_ref()
            .is_none_or(|run| run.observe().state != cell_runtime::RunState::Running)
        {
            return None;
        }
        self.host.as_ref().and_then(|host| host.clipboard_context())
    }
    fn complete_clipboard(&mut self, completion: eui::ClipboardCompletion) {
        if let Some(host) = &mut self.host {
            if let Err(error) = host.complete_clipboard(completion) {
                self.fail(error.to_string());
            }
        }
    }
    fn can_close_host_window(&mut self) -> bool {
        self.stop();
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        vec![
            NativeMenuGroup::new(
                "文件",
                [
                    NativeMenuItem::new("open", "打开发布项目…")
                        .with_accelerator("CmdOrCtrl+O")
                        .with_enabled(self.pending_open_dialog.is_none()),
                    NativeMenuItem::new("stop", "停止"),
                ],
            ),
            NativeMenuGroup::new(
                "运行",
                [
                    NativeMenuItem::new("pause", "暂停"),
                    NativeMenuItem::new("resume", "继续"),
                ],
            ),
        ]
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        match command {
            "open" => self.pick_and_open(),
            "stop" => self.stop(),
            "pause" => {
                if let Err(error) = self.set_paused(true) {
                    self.fail(error);
                }
            }
            "resume" => {
                if let Err(error) = self.set_paused(false) {
                    self.fail(error);
                }
            }
            _ => return false,
        }
        true
    }
}
