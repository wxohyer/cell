//! 独立播放器外壳门面：定义 PlayerShell 状态与启动入口，并拆分外壳方法、EuiApplication 实现与单元测试子模块。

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

mod app_impl;
mod shell_methods;
#[cfg(test)]
mod tests;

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

