//! PlayerShell 生命周期、项目加载、运行控制与命令分发方法实现。

use super::*;

impl PlayerShell {
    pub(super) fn generation(&self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.loading.generation()
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.web_generation
        }
    }
    #[cfg(target_arch = "wasm32")]
    pub(super) fn poll_web_commands(&mut self) -> bool {
        let commands = crate::web::take_commands();
        let changed = !commands.is_empty();
        for command in commands {
            match command {
                WebCommand::Begin { generation } if generation >= self.web_generation => {
                    self.stop();
                    self.web_generation = generation;
                    self.loading_pending = true;
                    self.show_status("正在加载发布项目…");
                    crate::web::report_shell_state(generation, "loading", None);
                }
                WebCommand::Ready { generation } if generation == self.web_generation => {
                    self.loading_pending = false;
                    self.show_status("项目已准备就绪，请点击网页上的“开始”。");
                    crate::web::report_shell_state(generation, "ready", None);
                }
                WebCommand::Install {
                    generation,
                    input,
                    registry,
                    context,
                } if generation == self.web_generation => {
                    match self.install_input(input, registry, &context) {
                        Ok(()) => crate::web::report_shell_state(generation, "running", None),
                        Err(error) => {
                            self.fail(&error);
                        }
                    }
                }
                WebCommand::Failed {
                    generation,
                    message,
                } if generation == self.web_generation => {
                    self.fail(&message);
                }
                WebCommand::SetPaused { generation, paused }
                    if generation == self.web_generation && self.run.is_some() =>
                {
                    match self.set_paused(paused) {
                        Ok(()) => crate::web::report_shell_state(
                            self.web_generation,
                            if paused { "paused" } else { "running" },
                            None,
                        ),
                        Err(error) => {
                            self.fail(&error);
                        }
                    }
                }
                WebCommand::Stop { generation } if generation >= self.web_generation => {
                    self.stop();
                    self.web_generation = generation;
                    crate::web::report_shell_state(generation, "stopped", None);
                }
                WebCommand::Dispose { generation } if generation >= self.web_generation => {
                    self.stop();
                    self.web_generation = generation;
                    crate::web::report_shell_state(generation, "disposed", None);
                }
                _ => {} // A late preparation result never installs an old Run.
            }
        }
        changed
    }
    pub(super) fn show_status(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.runtime
            .scene_mut()
            .with_widget_mut(self.status, |widget| {
                if let Some(widget) = widget.as_any_mut().downcast_mut::<Text>() {
                    widget.set_content(text);
                }
            });
    }
    pub(super) fn fail(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.stop();
        eprintln!("Cell: {message}");
        self.error = Some(message.clone());
        self.show_status(format!(
            "无法运行发布项目\n\n{message}\n\n请重新选择 .cellapp 项目。"
        ));
        #[cfg(target_arch = "wasm32")]
        crate::web::report_shell_state(self.web_generation, "failed", Some(&message));
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        // Retire before scheduling; a bad replacement never restores an old Run.
        self.stop();
        self.loading
            .schedule(path.to_owned(), self.profile.clone())?;
        self.loading_pending = true;
        self.show_status("正在加载发布项目…");
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn install_package(
        &mut self,
        path: &Path,
        package: package::LoadedPackage<package::FileRangeSource>,
    ) -> Result<(), String> {
        let candidate = pollster::block_on(
            package.into_cpu_candidate(cell_storage::OperationContext::default()),
        )?;
        self.install_cpu_candidate(path, candidate)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn install_cpu_candidate(
        &mut self,
        path: &Path,
        candidate: crate::prepare::CpuPreparedPackage<package::FileRangeSource>,
    ) -> Result<(), String> {
        let metrics_started =
            log::log_enabled!(target: "cell_load_metrics", log::Level::Debug).then(Instant::now);
        let (content_id, resource_count) = candidate.summary();
        let context = candidate.context().clone();
        context.check(0).map_err(|e| e.to_string())?;
        let registry = cell_ui_eui::widget_registry().map_err(|e| e.to_string())?;
        // This explicit launch action is local policy, never a package approval flag.
        let input_result = pollster::block_on(candidate.finish(
            &registry,
            ExecutionPolicy {
                allow_external_functions: true,
            },
        ));
        if let Some(started) = metrics_started
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            log::debug!(target: "cell_load_metrics",
                "event=main_finish_complete controller_generation={} elapsed_us={} ok={} thread={:?}",
                self.generation(), started.elapsed().as_micros(), input_result.is_ok(), std::thread::current().id());
        }
        let mut input = input_result?;
        #[cfg(unix)]
        if !input.function_libraries.is_empty() {
            Arc::get_mut(&mut input)
                .ok_or("运行输入已被意外共享")?
                .native_helper = Some(native_helper_provider()?);
        }
        self.install_input(input, registry, &context)?;
        if let Some(started) = metrics_started
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            log::debug!(target: "cell_load_metrics",
                "event=run_published controller_generation={} elapsed_from_main_entry_us={} resources={} thread={:?}",
                self.generation(), started.elapsed().as_micros(), resource_count, std::thread::current().id());
        }
        println!(
            "CELL_LOADED content={} resources={} file={}",
            content_id,
            resource_count,
            path.display()
        );
        Ok(())
    }
    /// Single installation path: only a trusted platform launch hands over checked input.
    pub(super) fn install_input(
        &mut self,
        input: Arc<PreparedPlayerInput>,
        registry: eui::WidgetFactoryRegistry,
        context: &cell_storage::OperationContext,
    ) -> Result<(), String> {
        context.check(0).map_err(|e| e.to_string())?;
        let ui = cell_player::ui::host::RuntimeUiHost::new_with_window_focus(
            input.clone(),
            registry,
            self.runtime.font_atlas(),
            self.runtime.image_atlas(),
            Theme::default(),
            self.last_window_focus.unwrap_or(false),
        );
        let mut host = ApplicationRuntimeHost::new(input.clone(), ui)?;
        #[cfg(target_arch = "wasm32")]
        host.scene_host.set_audio_device(self.audio.clone());
        if let Some(waker) = &self.waker {
            host.set_runtime_progress_waker(Some(waker.clone()));
        }
        context.check(0).map_err(|e| e.to_string())?;
        let run_start_metrics =
            log::log_enabled!(target: "cell_load_metrics", log::Level::Debug).then(Instant::now);
        let run_result = ApplicationRun::start(input, &mut host);
        if let Some(started) = run_start_metrics
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            log::debug!(target: "cell_load_metrics",
                "event=run_start_complete controller_generation={} elapsed_us={} ok={}",
                self.generation(), started.elapsed().as_micros(), run_result.is_ok());
        }
        let mut run = run_result?;
        if let Err(error) = context.check(0) {
            run.stop(&mut host);
            return Err(error.to_string());
        }
        self.diagnostics = DiagnosticFeedback::default();
        for line in self.diagnostics.collect(&run.observe(), None) {
            eprintln!("Cell runtime: {line}");
        }
        self.loading_pending = false;
        self.run = Some(run);
        self.host = Some(host);
        self.error = None;
        self.outputs.clear();
        self.screen_output_epoch = Some(0);
        self.composition.clear();
        self.scene_view.clear();
        self.show_status("");
        Ok(())
    }
    pub fn stop(&mut self) {
        // A chooser may still be an OS sheet. Keep its one pending future until
        // completion; cancelling the loading generation below revokes its result.
        let stop_metrics =
            log::log_enabled!(target: "cell_load_metrics", log::Level::Debug).then(Instant::now);
        if self.image.retire()
            && let Some(wake) = &self.waker
        {
            wake();
        }
        self.navigation.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let cancel_metrics = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
                .then(Instant::now);
            self.loading.cancel();
            if let Some(started) = cancel_metrics
                && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
            {
                log::debug!(target: "cell_load_metrics", "event=stop_loading_cancel elapsed_us={}", started.elapsed().as_micros());
            }
            let staged_metrics = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
                .then(|| (Instant::now(), self.preparing.is_some()));
            drop(self.preparing.take());
            if let Some((started, had_candidate)) = staged_metrics
                && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
            {
                log::debug!(target: "cell_load_metrics", "event=stop_staged_candidate_drop elapsed_us={} had_candidate={}", started.elapsed().as_micros(), had_candidate);
            }
        }
        self.loading_pending = false;
        let run_drop_metrics = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
            .then(|| (Instant::now(), self.run.is_some(), self.host.is_some()));
        if let (Some(run), Some(host)) = (&mut self.run, &mut self.host) {
            host.scene_host.cancel_camera_navigation();
            for implementation in &host.prepared_input().function_libraries.implementations {
                implementation.grant.revoke();
            }
            for implementation in &host.prepared_input().sync_functions.implementations {
                implementation.grant.revoke();
            }
            run.stop(host);
        }
        self.run = None;
        self.host = None;
        self.error = None;
        self.diagnostics = DiagnosticFeedback::default();
        self.outputs.clear();
        self.screen_output_epoch = Some(0);
        self.composition.clear();
        self.last_ui_mesh = None;
        self.scene_view.clear();
        if let Some((started, had_run, had_host)) = run_drop_metrics
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            log::debug!(target: "cell_load_metrics", "event=stop_run_host_view_drop elapsed_us={} had_run={} had_host={}", started.elapsed().as_micros(), had_run, had_host);
        }
        self.show_status("Cell\n\n请选择已发布的 .cellapp 项目。");
        if let Some(started) = stop_metrics
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            log::debug!(target: "cell_load_metrics", "event=stop_return elapsed_us={} controller_generation={} scope=control_return_not_gpu_completion", started.elapsed().as_micros(), self.generation());
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn poll_loading(&mut self) {
        // A completed CPU candidate is staged for one whole UI frame. That frame
        // paints Preparing before the non-divisible main-thread materialization.
        if let Some((generation, path, package)) = self.preparing.take() {
            if generation == self.generation() {
                if let Err(error) = self.install_cpu_candidate(&path, package) {
                    self.fail(error);
                }
            }
            return;
        }
        if let Some(completed) = self.loading.take_current() {
            if log::log_enabled!(target: "cell_load_metrics", log::Level::Debug) {
                log::debug!(target: "cell_load_metrics", "event=candidate_received generation={} ok={} thread={:?}", completed.generation, completed.result.is_ok(), std::thread::current().id());
            }
            match completed.result {
                Ok((path, package)) => {
                    self.preparing = Some((completed.generation, path, package));
                    self.show_status("正在准备运行环境…");
                }
                Err(error) => self.fail(error),
            }
        }
    }
    pub(super) fn advance(&mut self, delta: Duration, presentation: bool) -> bool {
        let (Some(run), Some(host)) = (&mut self.run, &mut self.host) else {
            return false;
        };
        let epoch = self.frame_driver.work_epoch();
        let report = match run.drive_frame(
            host,
            delta,
            cell_player::driver::AdvanceOptions {
                presentation,
                ..Default::default()
            },
            epoch,
        ) {
            Ok(report) => report,
            Err(error) => {
                self.fail(error.to_string());
                return true;
            }
        };
        let fresh = self
            .diagnostics
            .collect(&run.observe(), report.tick.as_ref());
        for line in &fresh {
            eprintln!("Cell runtime: {line}");
        }
        let outputs = host.take_outputs();
        let changed = !outputs.is_empty() || !fresh.is_empty();
        for output in outputs {
            if output.channel == blueprint::RuntimeMessageChannel::Console {
                println!("{}", output.text);
            }
            if output.channel == blueprint::RuntimeMessageChannel::Screen {
                self.screen_output_epoch = self
                    .screen_output_epoch
                    .and_then(|epoch| epoch.checked_add(1));
                let message = blueprint::ScreenMessage {
                    text: output.text.clone(),
                    color: output.color,
                    duration: output.duration,
                    key: output.key.clone(),
                };
                if let Some(key) = &message.key {
                    self.outputs
                        .retain(|(previous, _)| previous.key.as_ref() != Some(key));
                }
                if self.outputs.len() == 16 {
                    self.outputs.remove(0);
                }
                self.outputs.push((
                    message,
                    Instant::now()
                        .checked_add(output.duration)
                        .unwrap_or_else(Instant::now),
                ));
            }
        }
        // The shared driver has concrete ready work. Re-arm its Host turn,
        // independently of whether the shell chooses to draw another frame.
        if report.request_progress {
            if let Some(wake) = &self.waker {
                wake();
            }
        }
        changed || report.request_progress
    }
    pub(super) fn diagnostic_semantics(&self) -> Option<eui::SemanticsNode> {
        if self.diagnostics.lines.is_empty() {
            return None;
        }
        Some(eui::SemanticsNode {
            id: self.status,
            owner: self.status,
            clips_children: false,
            bounds: Rect::from_min_max(Vec2::new(0., (self.size.y - 104.).max(0.)), self.size),
            enabled: true,
            focused: false,
            semantics: eui::WidgetSemantics {
                role: eui::SemanticsRole::Alert,
                label: Some("项目运行诊断".into()),
                description: Some(
                    self.diagnostics
                        .lines
                        .iter()
                        .rev()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                read_only: true,
                ..Default::default()
            },
            children: vec![],
        })
    }
    pub fn set_paused(&mut self, paused: bool) -> Result<(), String> {
        self.navigation.clear();
        let (Some(run), Some(host)) = (&mut self.run, &mut self.host) else {
            return Ok(());
        };
        host.scene_host.cancel_camera_navigation();
        if paused {
            run.pause()?;
        } else {
            run.resume()?;
        }
        // The Runtime state and all shared UI/Scene/function gates change in
        // the same menu turn; paused frames do not pump ordinary input.
        host.synchronize_gate(run.observe().state)
            .map_err(|e| e.to_string())
    }
    pub(super) fn check_execution(&self) -> Result<(), String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if let Some(error) = self.diagnostics.failure() {
            return Err(error);
        }
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn pick_and_open(&mut self) {
        if self.pending_open_dialog.is_some() {
            return;
        }
        let Some(wake) = self.waker.clone() else {
            eprintln!("Cell 文件选择失败：主窗口服务尚未接入");
            return;
        };
        let parent = match eui_winit::native_dialog::parent(&self.host_window) {
            Ok(parent) => parent,
            Err(error) => {
                eprintln!("Cell 文件选择失败：{error}");
                return;
            }
        };
        #[cfg(feature = "native-file-dialog")]
        {
            // Construct on the running Host thread with its exact window. The
            // macOS bridge rejects every context that could make rfd runModal.
            let selection = rfd::AsyncFileDialog::new()
                .set_parent(parent.as_ref())
                .add_filter("Cell 已发布项目", &["cellapp"])
                .pick_file();
            log::debug!(target: "cell_host_trace", "native_open_dialog created explicit_parent=true controller_generation={}", self.generation());
            self.begin_open_dialog(
                Box::pin(async move { selection.await.map(|file| file.path().to_path_buf()) }),
                wake,
            );
        }
        #[cfg(not(feature = "native-file-dialog"))]
        {
            let _ = (parent, wake);
            eprintln!("Cell 文件选择不可用：当前构建未启用 native-file-dialog feature");
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn begin_open_dialog(
        &mut self,
        future: Pin<Box<dyn Future<Output = Option<PathBuf>> + Send>>,
        wake: eui_winit::HostWaker,
    ) -> bool {
        if self.pending_open_dialog.is_some() {
            return false;
        }
        self.pending_open_dialog = Some(PendingOpenDialog {
            generation: self.generation(),
            future,
            waker: eui_winit::native_dialog::waker(wake),
        });
        // Register a waker before returning, including with an idle/occluded Host.
        self.poll_open_dialog();
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn poll_open_dialog(&mut self) -> bool {
        let Some(pending) = &mut self.pending_open_dialog else {
            return false;
        };
        let mut context = Context::from_waker(&pending.waker);
        let Poll::Ready(path) = pending.future.as_mut().poll(&mut context) else {
            return false;
        };
        let generation = pending.generation;
        self.pending_open_dialog = None;
        log::debug!(target: "cell_host_trace", "native_open_dialog completed selected={} admitted={} controller_generation={}", path.is_some(), generation == self.generation(), self.generation());
        // Stop/open/fail invalidate the generation, but do not claim that
        // dropping rfd's Future cancels its sheet. Until completion it stays single.
        if generation == self.generation()
            && let Some(path) = path
            && let Err(error) = self.open(&path)
        {
            self.fail(error);
        }
        true
    }
    pub(super) fn compose(
        &mut self,
        frame: UiFrame,
        scene: Option<blueprint::OwnerHandle>,
    ) -> UiFrame {
        let font = self.runtime.font_atlas();
        let images = self.runtime.image_atlas();
        let mut font = font.borrow_mut();
        let images = images.borrow();
        self.composition.shell(
            frame,
            self.run.as_ref().map(|run| run.session().run_id()),
            scene,
            self.image.id(),
            self.size,
            self.runtime.scene().scale_factor(),
            &self.outputs,
            self.screen_output_epoch,
            &self.diagnostics.lines,
            self.diagnostics.watermark,
            &mut font,
            &images,
        )
    }
}
