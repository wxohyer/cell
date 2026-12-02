//! Sole Native/Web presentation, input, scene and lifecycle shell around shared Player.
mod composition;
mod diagnostics;
mod navigation;
mod scene_image_retirement;
#[cfg(not(target_arch = "wasm32"))]
use crate::{package, prepare::ExecutionPolicy};
use cell_player::{
    ApplicationRun, application_runtime_host::ApplicationRuntimeHost,
    functions::diagnostics::LibraryAdvanceDriver, prepared::PreparedPlayerInput,
};
use diagnostics::DiagnosticFeedback;
use eui::{FontAtlas, Text, TextStyle, Theme, UiFrame, UiRuntime, UiScene, UiTextureAtlas, Widget};
use eui_winit::{EuiApplication, FrameOutput};
#[cfg(not(target_arch = "wasm32"))]
use eui_winit::{NativeMenuGroup, NativeMenuItem, WindowSpec};
use math::{Rect, Vec2};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    cell::RefCell,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Mutex,
    task::{Context, Poll, Waker},
};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use web_time::Instant;
#[cfg(not(target_arch = "wasm32"))]
thread_local! {static INITIAL:RefCell<Option<(Option<PathBuf>,String)>>=const{RefCell::new(None)};}

#[cfg(not(target_arch = "wasm32"))]
struct PendingOpenDialog {
    generation: u64,
    future: Pin<Box<dyn Future<Output = Option<PathBuf>> + Send>>,
    waker: Waker,
}
#[cfg(not(target_arch = "wasm32"))]
pub fn run(path: Option<PathBuf>, profile: String) -> anyhow::Result<()> {
    INITIAL.with(|slot| *slot.borrow_mut() = Some((path, profile)));
    eui_winit::run_app::<PlayerShell>(WindowSpec::new("Cell", (1280, 800)).with_min_size(320, 240))
}
/// The supported local host policy; loading a file never extends this set.
pub fn capabilities() -> BTreeSet<String> {
    let mut values = BTreeSet::from(["render.raster".into()]);
    for entry in cell_player::functions::builtin::catalog() {
        for function in &entry.library.functions {
            values.extend(function.capabilities.iter().cloned());
        }
    }
    // External compute profiles have no ambient filesystem/network authority.
    values
}
/// Browser transport commands contain checked runtime inputs, never author state.
#[cfg(target_arch = "wasm32")]
pub(crate) enum WebCommand {
    Begin {
        generation: u64,
    },
    Ready {
        generation: u64,
    },
    Install {
        generation: u64,
        input: Arc<PreparedPlayerInput>,
        registry: eui::WidgetFactoryRegistry,
        context: cell_storage::OperationContext,
    },
    Failed {
        generation: u64,
        message: String,
    },
    SetPaused {
        generation: u64,
        paused: bool,
    },
    Stop {
        generation: u64,
    },
    Dispose {
        generation: u64,
    },
}

pub struct PlayerShell {
    diagnostics: DiagnosticFeedback,
    runtime: UiRuntime,
    status: eui::WidgetId,
    run: Option<ApplicationRun<PreparedPlayerInput>>,
    host: Option<ApplicationRuntimeHost>,
    frame_driver: LibraryAdvanceDriver,
    #[cfg(not(target_arch = "wasm32"))]
    profile: String,
    error: Option<String>,
    scene_view: cell_player::scene::execution_view::SceneExecutionView,
    navigation: navigation::CameraNavigation,
    image: scene_image_retirement::SceneImageRetirement,
    size: Vec2,
    waker: Option<eui_winit::HostWaker>,
    #[cfg(not(target_arch = "wasm32"))]
    host_window: eui_winit::NativeHostWindow,
    #[cfg(not(target_arch = "wasm32"))]
    pending_open_dialog: Option<PendingOpenDialog>,
    outputs: Vec<(blueprint::ScreenMessage, Instant)>,
    focused_region: Option<String>,
    // Last observed OS fact survives Stop/Loading; shared Host owns input gates.
    last_window_focus: Option<bool>,
    last_ui_mesh: Option<eui::SharedUiMesh>,
    composition: composition::CompositionCaches,
    screen_output_epoch: Option<u64>,
    #[cfg(not(target_arch = "wasm32"))]
    loading: crate::loading::LoadingController<(
        PathBuf,
        crate::prepare::CpuPreparedPackage<package::FileRangeSource>,
    )>,
    #[cfg(not(target_arch = "wasm32"))]
    loading_wake: Arc<Mutex<Option<eui_winit::HostWaker>>>,
    #[cfg(not(target_arch = "wasm32"))]
    preparing: Option<(
        u64,
        PathBuf,
        crate::prepare::CpuPreparedPackage<package::FileRangeSource>,
    )>,
    loading_pending: bool,
    font_status_recovery: bool,
    #[cfg(target_arch = "wasm32")]
    web_generation: u64,
    #[cfg(target_arch = "wasm32")]
    audio: cell_player::audio_device::SharedAudioDevice,
}
impl PlayerShell {
    fn generation(&self) -> u64 {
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
    fn poll_web_commands(&mut self) -> bool {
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
    fn show_status(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.runtime
            .scene_mut()
            .with_widget_mut(self.status, |widget| {
                if let Some(widget) = widget.as_any_mut().downcast_mut::<Text>() {
                    widget.set_content(text);
                }
            });
    }
    fn fail(&mut self, message: impl Into<String>) {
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
    fn install_package(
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
    fn install_cpu_candidate(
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
    fn install_input(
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
    fn poll_loading(&mut self) {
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
    fn advance(&mut self, delta: Duration, presentation: bool) -> bool {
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
    fn diagnostic_semantics(&self) -> Option<eui::SemanticsNode> {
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
    fn check_execution(&self) -> Result<(), String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if let Some(error) = self.diagnostics.failure() {
            return Err(error);
        }
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn pick_and_open(&mut self) {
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
    #[cfg(not(target_arch = "wasm32"))]
    fn begin_open_dialog(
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
    fn poll_open_dialog(&mut self) -> bool {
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
    fn compose(&mut self, frame: UiFrame, scene: Option<blueprint::OwnerHandle>) -> UiFrame {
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
impl EuiApplication for PlayerShell {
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
                        host.update_input_frame_in_regions(
                            run.session_mut(),
                            &input_regions,
                            input,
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
        FrameOutput::new(frame.mesh, frame.mesh_changed)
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
#[cfg(unix)]
fn native_helper_provider() -> Result<cell_player::platform::NativeHelperProvider, String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(Arc::new(move || {
        cell_player::platform::helper::plan_at(
            &executable,
            option_env!("CELL_FUNCTION_HELPER_SHA256"),
            cell_player::platform::helper::POLICY_VERSION,
        )
    }))
}

/// The same installed Host and driver, without a window, for output equivalence checks.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_headless(path: &Path, profile: String, ticks: u32) -> Result<(), String> {
    let mut app = PlayerShell::init();
    app.profile = profile;
    // CLI execution intentionally has no window; it uses the same loader and
    // installer synchronously, then the same shared driver.
    let package = package::open_file(path, &app.profile, &capabilities())?;
    app.install_package(path, package)?;
    for _ in 0..ticks.clamp(1, 100_000) {
        app.frame_driver.begin_frame();
        app.advance(Duration::from_millis(16), true);
        app.frame_driver.end_frame();
        if let Err(error) = app.check_execution() {
            app.stop();
            return Err(error);
        }
        if app.host.as_ref().is_some_and(|host| host.pending_len() > 0) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    // Fixed simulation frames can finish before a real helper process does.
    // Continue normal zero-GPU turns under a real wall-clock bound; a receipt
    // is never fabricated by spinning the VM or reporting a still-pending task.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut previous = Instant::now();
    while app.host.as_ref().is_some_and(|host| host.pending_len() > 0) {
        if Instant::now() >= deadline {
            app.stop();
            return Err("无窗口运行等待异步任务超过10秒，已取消本次Run".into());
        }
        std::thread::sleep(Duration::from_millis(4));
        let now = Instant::now();
        let delta = now.saturating_duration_since(previous);
        previous = now;
        app.frame_driver.begin_frame();
        app.advance(delta, true);
        app.frame_driver.end_frame();
        if let Err(error) = app.check_execution() {
            app.stop();
            return Err(error);
        }
    }
    if let Some(run) = &app.run {
        let observation = run.observe();
        for line in app.diagnostics.collect(&observation, None) {
            eprintln!("Cell runtime: {line}");
        }
    }
    if let Err(error) = app.check_execution() {
        app.stop();
        return Err(error);
    }
    if let Some(run) = &app.run {
        println!("CELL_RUN_STATE {:?}", run.observe().state);
    }
    app.stop();
    Ok(())
}

fn region_layout(size: Vec2, names: &[String]) -> std::collections::BTreeMap<String, Rect> {
    let active = ["left", "main", "right"]
        .into_iter()
        .filter(|name| names.iter().any(|actual| actual == name))
        .collect::<Vec<_>>();
    let mut result = std::collections::BTreeMap::new();
    let mut x = 0.;
    for name in &active {
        let fraction = if active.len() == 3 {
            if *name == "main" { 0.5 } else { 0.25 }
        } else {
            1. / active.len() as f32
        };
        let right = x + size.x * fraction;
        result.insert(
            (*name).to_string(),
            Rect::from_min_max(Vec2::new(x, 0.), Vec2::new(right, size.y)),
        );
        x = right;
    }
    result
}

#[cfg(all(test, not(target_arch = "wasm32")))]
fn focus_window_for_test(app: &mut PlayerShell, size: Vec2) {
    let mut collector = input::UiInputCollector::default();
    collector.focus_gained();
    app.update(&collector.next_frame_with_delta(None, 0.), size);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    fn artifact(fault: bool, label: &str) -> PathBuf {
        let directory = PathBuf::from("/Volumes/App/codex/cell-player/p4/runtime-faults");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!(
            "{label}-{}.cellapp",
            if fault { "fault" } else { "normal" }
        ));
        std::fs::write(&path, crate::package::tests::native_runtime_fixture(fault)).unwrap();
        path
    }
    #[test]
    fn font_failure_stops_real_run_revokes_installation_and_offers_only_one_input_free_status() {
        let path = artifact(false, "font-failure");
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        let mut app = PlayerShell::init();
        app.install_package(&path, package).unwrap();
        let input = app.host.as_ref().unwrap().prepared_input().clone();
        let installation = input.installation.as_ref().unwrap().clone();
        assert!(installation.is_active());
        app.ui_preparation_failed(eui::FontLoadError::AtlasCapacity);
        assert!(app.run.is_none());
        assert!(app.host.is_none());
        assert!(!installation.is_active());
        assert!(app.error.as_ref().unwrap().contains("字体准备失败"));
        let status = app
            .ui_preparation_recovery_frame(Vec2::new(640., 480.))
            .unwrap();
        assert!(!status.mesh.glyphs.is_empty());
        assert!(app.runtime.font_atlas().borrow().last_error().is_none());
        assert!(
            app.ui_preparation_recovery_frame(Vec2::new(640., 480.))
                .is_none()
        );
        app.suspended_ui_window_focus(false);
        assert_eq!(app.last_window_focus, Some(false));
        assert!(
            app.run.is_none(),
            "status recovery never revives the failed Run"
        );
    }

    #[test]
    fn stop_and_error_queue_scene_image_retirement_without_a_gpu_frame_or_active_host() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let wakes = Arc::new(AtomicUsize::new(0));
        let observed = wakes.clone();
        let mut app = PlayerShell::init();
        app.set_host_waker(Arc::new(move || {
            observed.fetch_add(1, Ordering::SeqCst);
        }));
        let old = app.image.id();
        // Pure lifecycle fixture: the encoder's only input is its actual registry lookup.
        // Real registry/physical-pin behavior is covered by the explicit GPU regression.
        app.image.observe_registered(true);
        app.stop();
        assert!(app.host.is_none());
        assert!(app.run.is_none());
        assert_ne!(app.image.id(), old);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        app.stop();
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            1,
            "repeated Stop adds no retirement work"
        );
        let mut retired = Vec::new();
        app.image.drain(|id| retired.push(id));
        assert_eq!(retired, vec![old]);
        let failed = app.image.id();
        app.image.observe_registered(true);
        app.fail("producer failed after target registration");
        assert!(app.error.as_ref().unwrap().contains("producer failed"));
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        let mut retired = Vec::new();
        app.image.drain(|id| retired.push(id));
        assert_eq!(retired, vec![failed]);
        assert_ne!(app.image.id(), failed);
    }

    #[test]
    fn real_vm_fault_is_visible_in_native_feedback_without_changing_instance_fault_policy() {
        let path = artifact(true, "gui");
        let mut app = PlayerShell::init();
        let loaded = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, loaded).unwrap();
        app.frame_driver.begin_frame();
        app.advance(Duration::from_millis(16), true);
        app.frame_driver.end_frame();
        assert!(
            app.error.is_none(),
            "an instance fault must not turn into a global Native fail/stop"
        );
        assert!(app.run.is_some());
        assert!(
            app.diagnostics
                .lines
                .iter()
                .any(|line| line.contains("division by zero"))
        );
        assert!(app.check_execution().is_err());
        let watermark = app.diagnostics.watermark;
        let lines = app.diagnostics.lines.clone();
        app.advance(Duration::from_millis(16), true);
        assert_eq!(app.diagnostics.watermark, watermark);
        assert_eq!(app.diagnostics.lines, lines);
        app.size = Vec2::new(640., 360.);
        let frame = app
            .runtime
            .update_with_input(app.size, &input::UiInputFrame::default());
        let shown = app.compose(frame, None);
        assert!(
            !shown.mesh.glyphs.is_empty(),
            "runtime diagnostics must contribute a visible Native frame"
        );
        assert_eq!(
            app.accessibility_tree().unwrap().semantics.role,
            eui::SemanticsRole::Alert
        );
        app.stop();
        assert_eq!(app.diagnostics.watermark, 0);
        assert!(app.diagnostics.lines.is_empty());
        let normal = artifact(false, "gui");
        let loaded = package::open_file(&normal, "", &capabilities()).unwrap();
        app.install_package(&normal, loaded).unwrap();
        app.advance(Duration::from_millis(16), true);
        assert!(app.check_execution().is_ok());
        assert!(app.diagnostics.lines.is_empty());
        // Supplementary presentation-window check. The actual fault evidence
        // above comes from the loader/VM; diagnostic presence alone is not an
        // uncaught fault (captured business failures have no TickReport faults).
        let mut observation = app.run.as_ref().unwrap().observe();
        observation.diagnostics_total = 100;
        observation.diagnostics = (0..100)
            .map(|i| cell_runtime::RuntimeError::host_failure(format!("diagnostic {i}")))
            .collect();
        let mut feedback = DiagnosticFeedback::default();
        assert_eq!(feedback.collect(&observation, None).len(), 8);
        assert_eq!(feedback.lines.len(), 8);
        assert!(feedback.failure().is_none());
        assert!(feedback.collect(&observation, None).is_empty());
        app.stop();
    }
    #[test]
    fn headless_real_release_vm_fault_returns_error_and_normal_output_remains_success() {
        let fault = artifact(true, "headless");
        let normal = artifact(false, "headless");
        let error = run_headless(&fault, String::new(), 2).unwrap_err();
        assert!(error.contains("division by zero"));
        assert!(error.contains("未捕获故障"));
        run_headless(&normal, String::new(), 2).unwrap();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod service_tests {
    use super::*;
    #[test]
    fn real_builtin_finishes_from_distinct_idle_host_turns_without_drawing_or_clock_advance() {
        const ROUNDS: i64 = 100_000;
        let directory = PathBuf::from("/Volumes/App/codex/cell-player/p4/runtime-faults");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("native-idle-builtin.cellapp");
        std::fs::write(
            &path,
            crate::package::tests::native_builtin_service_fixture(ROUNDS),
        )
        .unwrap();
        let mut app = PlayerShell::init();
        let (send, recv) = std::sync::mpsc::channel();
        app.set_host_waker(Arc::new(move || {
            let _ = send.send(());
        }));
        let loaded = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, loaded).unwrap();
        app.frame_driver.begin_frame();
        app.advance(Duration::ZERO, true);
        app.frame_driver.end_frame();
        assert!(app.host.as_ref().unwrap().has_pending_builtins());
        let initial_time = app.run.as_ref().unwrap().observe().active_time;
        // A real next Host notification may arrive after the previous 2ms soft
        // allowance expired. Do not refresh that allowance within one UI frame.
        std::thread::sleep(Duration::from_millis(4));
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut turns = 0;
        let mut completed = 0;
        while app.host.as_ref().unwrap().has_pending_builtins()
            || app.run.as_ref().unwrap().observe().tasks > 0
        {
            assert!(
                Instant::now() < deadline,
                "real builtin did not complete from idle Host notifications"
            );
            recv.recv_timeout(Duration::from_secs(5))
                .expect("builtin must issue a genuine Host notification");
            app.service_host_work();
            turns += 1;
            assert!(!app.frame_driver.in_frame());
            app.check_execution().unwrap();
            let run = app.run.as_ref().unwrap().observe();
            let progress = app
                .host
                .as_ref()
                .unwrap()
                .diagnostic_snapshot(run.run, run.state);
            completed = completed.max(
                progress
                    .rows
                    .iter()
                    .map(|row| row.completed)
                    .max()
                    .unwrap_or(0),
            );
            assert_eq!(run.active_time, initial_time);
        }
        assert!(turns > 1);
        assert_eq!(completed, ROUNDS as u64);
        // A service callback that occurs inside a normal frame must continue
        // using that frame's original epoch rather than obtaining fresh quota.
        app.frame_driver.begin_frame();
        let epoch = app.frame_driver.work_epoch();
        app.service_host_work();
        assert!(app.frame_driver.in_frame());
        assert_eq!(app.frame_driver.work_epoch(), epoch);
        app.frame_driver.end_frame();
        app.stop();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod nonblocking_open_tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    #[derive(Default)]
    struct ChoiceState {
        value: Option<Option<PathBuf>>,
        waker: Option<Waker>,
    }
    struct ChoiceFuture {
        state: Arc<Mutex<ChoiceState>>,
        polls: Arc<AtomicUsize>,
    }
    struct ChoiceCompletion(Arc<Mutex<ChoiceState>>);
    impl Future for ChoiceFuture {
        type Output = Option<PathBuf>;
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            self.polls.fetch_add(1, Ordering::SeqCst);
            let mut state = self.state.lock().unwrap();
            if let Some(value) = state.value.take() {
                Poll::Ready(value)
            } else {
                state.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
    impl ChoiceCompletion {
        fn finish(&self, choice: Option<PathBuf>) {
            let waker = {
                let mut state = self.0.lock().unwrap();
                state.value = Some(choice);
                state.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
    fn choice() -> (Pin<Box<ChoiceFuture>>, ChoiceCompletion, Arc<AtomicUsize>) {
        let state = Arc::new(Mutex::new(ChoiceState::default()));
        let polls = Arc::new(AtomicUsize::new(0));
        (
            Box::pin(ChoiceFuture {
                state: state.clone(),
                polls: polls.clone(),
            }),
            ChoiceCompletion(state),
            polls,
        )
    }
    fn wake() -> (eui_winit::HostWaker, mpsc::Receiver<()>) {
        let (send, receive) = mpsc::channel();
        (
            Arc::new(move || {
                let _ = send.send(());
            }),
            receive,
        )
    }
    struct Package {
        directory: PathBuf,
        path: PathBuf,
    }
    impl Package {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir().join(format!(
                "cell-open-dialog-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&directory).unwrap();
            let path = directory.join("Published.cellapp");
            std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
            Self { directory, path }
        }
    }
    impl Drop for Package {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }
    fn installed(path: &Path) -> PlayerShell {
        let mut app = PlayerShell::init();
        let package = package::open_file(path, "", &capabilities()).unwrap();
        app.install_package(path, package).unwrap();
        app
    }
    fn finish_loading(app: &mut PlayerShell) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.run.is_none() {
            app.update(&Default::default(), Vec2::new(640., 360.));
            assert!(app.error.is_none(), "{:?}", app.error);
            assert!(
                Instant::now() < deadline,
                "original loader did not install selected package"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn cancel_keeps_the_live_run_and_only_one_chooser_is_polled() {
        let package = Package::new();
        let mut app = installed(&package.path);
        let run = app.run.as_ref().unwrap().observe().run;
        let generation = app.loading.generation();
        let (wake, notified) = wake();
        app.set_host_waker(wake.clone());
        let (first, complete, polls) = choice();
        assert!(app.begin_open_dialog(first, wake.clone()));
        assert_eq!(
            polls.load(Ordering::SeqCst),
            1,
            "register notification before returning"
        );
        let (second, _, second_polls) = choice();
        assert!(!app.begin_open_dialog(second, wake));
        assert_eq!(second_polls.load(Ordering::SeqCst), 0);
        complete.finish(None);
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(
            app.pending_open_dialog.is_some(),
            "callback does not touch App"
        );
        assert!(app.service_host_work());
        assert!(app.pending_open_dialog.is_none());
        assert_eq!(app.run.as_ref().unwrap().observe().run, run);
        assert_eq!(app.loading.generation(), generation);
        app.pick_and_open(); // No weak parent: rejects before invoking any real rfd.
        assert!(app.pending_open_dialog.is_none());
        assert_eq!(app.run.as_ref().unwrap().observe().run, run);
        app.stop();
    }

    #[test]
    fn selected_path_is_consumed_by_a_host_service_turn_and_uses_the_original_loader() {
        let package = Package::new();
        let mut app = PlayerShell::init();
        let (wake, notified) = wake();
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake);
        complete.finish(Some(package.path.clone()));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(!app.loading_pending);
        assert!(app.service_host_work());
        assert!(app.loading_pending);
        finish_loading(&mut app);
        assert_eq!(
            app.run.as_ref().unwrap().observe().state,
            cell_runtime::RunState::Running
        );
        app.stop();
    }

    #[test]
    fn stop_and_programmatic_open_revoke_old_picker_results_without_reopening_them() {
        let package = Package::new();
        let mut app = PlayerShell::init();
        let (wake, notified) = wake();
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake.clone());
        app.stop();
        let retired_generation = app.loading.generation();
        complete.finish(Some(package.directory.join("MustNotOpen.cellapp")));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        app.service_host_work();
        assert!(!app.loading_pending);
        assert_eq!(app.loading.generation(), retired_generation);
        assert!(app.error.is_none());
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake);
        app.open(&package.path).unwrap();
        let selected_generation = app.loading.generation();
        complete.finish(Some(package.directory.join("StaleSelection.cellapp")));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        app.service_host_work();
        assert_eq!(app.loading.generation(), selected_generation);
        finish_loading(&mut app);
        app.stop();
    }

    #[test]
    fn fault_retirement_prevents_late_selection_from_clearing_the_failure() {
        let mut app = PlayerShell::init();
        let (wake, notified) = wake();
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake);
        app.fail("controlled runtime fault");
        complete.finish(Some(PathBuf::from("MustNotOpen.cellapp")));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
        app.service_host_work();
        assert_eq!(app.error.as_deref(), Some("controlled runtime fault"));
        assert!(!app.loading_pending);
    }

    #[test]
    fn close_and_drop_allow_a_late_callback_that_only_sends_the_host_notification() {
        let mut app = PlayerShell::init();
        let (wake, notified) = wake();
        let (future, complete, _) = choice();
        app.begin_open_dialog(future, wake);
        assert!(app.can_close_host_window());
        drop(app);
        complete.finish(Some(PathBuf::from("CannotResurrectApp.cellapp")));
        notified.recv_timeout(Duration::from_secs(1)).unwrap();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod paused_input_tests {
    use super::*;
    fn text_input(tree: &eui::SemanticsNode) -> Option<&eui::SemanticsNode> {
        if tree.semantics.role == eui::SemanticsRole::TextInput {
            return Some(tree);
        }
        tree.children.iter().find_map(text_input)
    }
    fn value(app: &PlayerShell) -> String {
        text_input(&app.accessibility_tree().unwrap())
            .unwrap()
            .semantics
            .value
            .clone()
            .unwrap()
    }
    fn set(app: &mut PlayerShell, target: eui::WidgetId, value: &str) {
        app.perform_accessibility_action_after_input(
            eui::SemanticsActionRequest {
                target,
                action: eui::SemanticsAction::SetValue(value.into()),
            },
            0,
        );
    }
    #[test]
    fn initial_platform_focus_sample_reaches_loading_host_without_refocusing_after_stop() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "cell-native-initial-focus-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("initial-focus-input.cellapp");
        std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let size = Vec2::new(640., 360.);
        let mut platform_input = input::InputManager::new();
        assert!(platform_input.seed_window_focus(true));
        app.update(platform_input.next_frame().ui(), size);
        assert_eq!(app.last_window_focus, Some(true));
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        app.update(&input::UiInputFrame::default(), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "seeded platform fact");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "seeded platform fact");
        platform_input.observe_window_focus(false);
        app.update(platform_input.next_frame().ui(), size);
        app.stop();
        assert!(
            !platform_input.seed_window_focus(true),
            "Stop cannot turn a stale sample into activation"
        );
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        app.update(&input::UiInputFrame::default(), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "must remain blocked");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "initial");
        app.stop();
        drop(app);
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn focus_lost_without_a_host_is_inherited_by_new_and_replacement_hosts() {
        let path = PathBuf::from(
            "/Volumes/App/codex/cell-player/p4/runtime-faults/native-initial-window-focus.cellapp",
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let size = Vec2::new(640., 360.);
        let mut collector = input::UiInputCollector::default();
        assert!(app.host.is_none());
        assert_eq!(app.last_window_focus, None);
        collector.focus_lost();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        assert_eq!(app.last_window_focus, Some(false));
        for _ in 0..2 {
            let package = package::open_file(&path, "", &capabilities()).unwrap();
            app.install_package(&path, package).unwrap();
            app.update(&input::UiInputFrame::default(), size);
            assert_eq!(
                app.run.as_ref().unwrap().observe().state,
                cell_runtime::RunState::Running
            );
            let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
            set(&mut app, target, "must not invent focus during install");
            app.update(&input::UiInputFrame::default(), size);
            assert_eq!(value(&app), "initial");
            assert!(app.clipboard_context().is_none());
            app.stop();
            assert_eq!(
                app.last_window_focus,
                Some(false),
                "Stop must not discard the observed OS fact"
            );
        }
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        collector.focus_gained();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "real gain permits new input");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "real gain permits new input");
        assert_eq!(app.last_window_focus, Some(true));
        collector.focus_lost();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        app.stop();
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        app.update(&input::UiInputFrame::default(), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "old active host focus must not revive");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "initial");
        app.stop();
    }
    #[test]
    fn paused_window_focus_loss_retires_ax_until_a_real_focus_gain() {
        let path = PathBuf::from(
            "/Volumes/App/codex/cell-player/p4/runtime-faults/native-paused-window-focus.cellapp",
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        let size = Vec2::new(640., 360.);
        focus_window_for_test(&mut app, size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "before pause");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "before pause");
        app.handle_native_menu_command("pause");
        let mut collector = input::UiInputCollector::default();
        collector.focus_lost();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        app.handle_native_menu_command("resume");
        set(&mut app, target, "unfocused must reject");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(
            value(&app),
            "before pause",
            "Resume must not invent an OS focus gain or replay the rejected AX value"
        );
        assert!(app.clipboard_context().is_none());
        collector.focus_gained();
        app.update(&collector.next_frame_with_delta(None, 0.), size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "fresh after focus gain");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "fresh after focus gain");
        app.stop();
    }

    #[test]
    fn real_native_ui_pause_retires_queued_and_paused_ax_actions_instead_of_replaying_on_resume() {
        let path = PathBuf::from(
            "/Volumes/App/codex/cell-player/p4/runtime-faults/native-paused-input.cellapp",
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, crate::package::tests::native_text_input_fixture()).unwrap();
        let mut app = PlayerShell::init();
        let package = package::open_file(&path, "", &capabilities()).unwrap();
        app.install_package(&path, package).unwrap();
        let size = Vec2::new(640., 360.);
        focus_window_for_test(&mut app, size);
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        assert_eq!(value(&app), "initial");
        set(&mut app, target, "running");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "running");
        set(&mut app, target, "queued before pause");
        app.handle_native_menu_command("pause");
        assert_eq!(
            app.run.as_ref().unwrap().observe().state,
            cell_runtime::RunState::Paused
        );
        set(&mut app, target, "paused must reject");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "running");
        assert!(app.clipboard_context().is_none());
        app.handle_native_menu_command("resume");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(
            value(&app),
            "running",
            "resume with no new input must not replay stale AX requests"
        );
        let target = text_input(&app.accessibility_tree().unwrap()).unwrap().id;
        set(&mut app, target, "fresh after resume");
        app.update(&input::UiInputFrame::default(), size);
        assert_eq!(value(&app), "fresh after resume");
        app.stop();
    }
}
