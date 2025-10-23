mod playground_app;
mod skybox_presets;

#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "openbsd",
    target_os = "netbsd"
))]
use log::warn;
use log::{error, info};
use playground_app::PlaygroundApp;
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "openbsd",
    target_os = "netbsd"
))]
use std::env;
use winit::event_loop::EventLoop;

fn main() {
    env_logger::init();
    // 仅在 Linux/类 Unix 平台检查显示环境变量；
    // macOS/Windows 使用 Metal/DX，无需依赖 DISPLAY/WAYLAND_*
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    {
        if env::var_os("DISPLAY").is_none()
            && env::var_os("WAYLAND_DISPLAY").is_none()
            && env::var_os("WAYLAND_SOCKET").is_none()
        {
            warn!(
                "未检测到图形显示环境变量（DISPLAY、WAYLAND_DISPLAY、WAYLAND_SOCKET），跳过启动渲染游乐场"
            );
            eprintln!(
                "未检测到图形显示环境变量（DISPLAY、WAYLAND_DISPLAY、WAYLAND_SOCKET），跳过启动渲染游乐场"
            );
            return;
        }
    }
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = PlaygroundApp::new();
    info!("starting render playground");
    if let Err(err) = event_loop.run_app(&mut app) {
        error!("渲染游乐场运行失败：{err}");
    }
}
