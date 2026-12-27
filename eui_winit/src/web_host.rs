//! Browser (WASM) host event loop, WebGPU/WebGL2 startup, and multi-window fallback.

#[cfg(target_arch = "wasm32")]
use std::sync::Arc;

#[cfg(target_arch = "wasm32")]
use eui::{UiFrame, UiRuntime};
#[cfg(target_arch = "wasm32")]
use input::{InputConfig, InputFrame, UiInputFrame};
#[cfg(target_arch = "wasm32")]
use math::Vec2;
#[cfg(target_arch = "wasm32")]
use render::{
    ActivityTransition, FramePolicy, FrameScheduler, SurfaceErrorAction, UiDebugMode,
    core::frame_resources::{FrameDemand, FrameResourceLimits},
    surface_error_action,
};
#[cfg(target_arch = "wasm32")]
use winit::dpi::{LogicalSize, PhysicalSize};
#[cfg(target_arch = "wasm32")]
use winit::event::WindowEvent;

#[cfg(target_arch = "wasm32")]
use crate::app::{
    EuiApplication, FrameOutput, HostFrameStats, HostUserEvent, HostWaker,
    MultiWindowEuiApplication, PendingApplicationWork, UiGpuFrame, UiSurfaceGpuFrame, WindowSpec,
    WindowTitleBarStyle, application_waker, application_work_requires_frame,
    deferred_application_work_flow,
};
#[cfg(target_arch = "wasm32")]
use crate::frame_admission::{physical_size_for_css_size, window_event_needs_ui_frame};
#[cfg(target_arch = "wasm32")]
use crate::host_state::{HostRenderError, HostState};
#[cfg(target_arch = "wasm32")]
use crate::native_loop::{request_redraw_on_resume, retry_occluded_surface, trace_window_event};

#[cfg(target_arch = "wasm32")]
pub(crate) use web::{clear_startup_status, set_startup_status};

#[cfg(target_arch = "wasm32")]
struct WebMultiWindowApplication<U: MultiWindowEuiApplication> {
    app: U,
}

#[cfg(target_arch = "wasm32")]
impl<U: MultiWindowEuiApplication> EuiApplication for WebMultiWindowApplication<U> {
    fn gpu_requirements() -> render::core::device_profile::GpuRequirements {
        U::gpu_requirements()
    }
    fn init() -> Self {
        Self { app: U::init() }
    }

    fn runtime(&self) -> &UiRuntime {
        self.app.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.app.runtime_mut()
    }

    fn input_config() -> InputConfig {
        U::input_config()
    }

    fn input_config_source() -> Option<&'static str> {
        U::input_config_source()
    }

    fn process_input(&mut self, input: &InputFrame, size: Vec2) {
        self.app.process_input(input, size);
    }

    fn can_close_host_window(&mut self) -> bool {
        self.app.can_close_host_window()
    }

    fn set_host_waker(&mut self, wake: HostWaker) {
        self.app.set_host_waker(wake);
    }

    fn service_host_work(&mut self) -> bool {
        self.app.service_host_work()
    }

    fn ui_preparation_failed(&mut self, error: eui::FontLoadError) {
        self.app.ui_preparation_failed(error);
    }
    fn ui_preparation_recovery_frame(&mut self, size: Vec2) -> Option<FrameOutput> {
        self.app.ui_preparation_recovery_frame(size)
    }
    fn suspended_ui_window_focus(&mut self, focused: bool) {
        self.app.suspended_ui_window_focus(focused);
    }

    fn retire_external_images(
        &mut self,
        images: &mut render::ui::external_image::ExternalImageRegistry,
    ) {
        self.app.retire_external_images(images);
    }

    fn retire_gpu_receipts(&mut self) -> bool {
        self.app.retire_gpu_receipts()
    }

    fn gpu_surface_unavailable(&mut self) {
        self.app.gpu_surface_unavailable();
    }

    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        self.app.encode_gpu_frame(frame);
    }

    fn gpu_ui_surface_plans(&self, plans: &mut Vec<eui::UiSurfacePlan>) {
        self.app.gpu_ui_surface_plans(plans);
    }

    fn invalidate_detached_ui_surface_residency(&mut self) {
        self.app.invalidate_detached_ui_surface_residency();
    }

    fn gpu_ui_surface_ready(
        &mut self,
        image: eui::ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        self.app.gpu_ui_surface_ready(image, generation, ready)
    }

    fn encode_gpu_frame_after_ui_surfaces(&mut self, frame: &mut UiSurfaceGpuFrame<'_>) {
        self.app.encode_gpu_frame_after_ui_surfaces(frame);
    }

    fn gpu_frame_presented(&mut self) {
        self.app.gpu_frame_presented();
    }

    fn observe_ui_surface_stats(&mut self, stats: render::ui::surface_cache::UiSurfaceStats) {
        self.app.observe_ui_surface_stats(stats);
    }

    fn gpu_frame_resource_limits(&self) -> FrameResourceLimits {
        self.app.gpu_frame_resource_limits()
    }
    fn gpu_frame_demand(&self) -> FrameDemand {
        self.app.gpu_frame_demand()
    }
    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        self.app.observe_host_frame(stats);
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.app.needs_continuous_redraw()
    }

    fn frame_policy(&self) -> FramePolicy {
        self.app.frame_policy()
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        self.app.ui_debug_mode()
    }

    fn ui_retained_layer_enabled(&self) -> bool {
        self.app.ui_retained_layer_enabled()
    }

    fn take_clipboard_text(&mut self) -> Option<String> {
        self.app.take_clipboard_text()
    }

    fn accessibility_tree(&self) -> Option<eui::SemanticsNode> {
        self.app.accessibility_tree()
    }
    fn accessibility_update_hint(&self) -> Option<bool> {
        self.app.accessibility_update_hint()
    }
    fn perform_accessibility_action_after_input(
        &mut self,
        request: eui::SemanticsActionRequest,
        event_count: usize,
    ) {
        self.app
            .perform_accessibility_action_after_input(request, event_count);
    }

    fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        self.app.clipboard_context()
    }

    fn complete_clipboard(&mut self, completion: eui::ClipboardCompletion) {
        self.app.complete_clipboard(completion);
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        self.app.update(input, size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let output = self.app.process_frame(frame, size);
        let error = anyhow::anyhow!("auxiliary EUI windows are unavailable on the Web host");
        for request in self.app.take_auxiliary_window_requests() {
            let (_spec, app) = request.into_parts();
            self.app.auxiliary_window_open_failed(app, &error);
        }
        output
    }
}

/// Web currently has one canvas. Requests are returned through the failure callback.
#[cfg(target_arch = "wasm32")]
pub fn run_multi_window_app<U: MultiWindowEuiApplication>(spec: WindowSpec) -> anyhow::Result<()> {
    run_app::<WebMultiWindowApplication<U>>(spec)
}

/// Launch an EUI application in the shared browser winit/wgpu host.
///
/// Browser WebGPU initialization is asynchronous, so this schedules the host
/// on the browser event loop and returns after startup has been requested.
#[cfg(target_arch = "wasm32")]
pub fn run_app<U: EuiApplication>(spec: WindowSpec) -> anyhow::Result<()> {
    web::run_app::<U>(spec)
}

/// An owner-scoped browser host. Disposal is asynchronous; a replacement host
/// can be created once `is_closed` confirms that winit retired the old loop.
#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
pub struct WebHostHandle {
    requested: std::rc::Rc<std::cell::Cell<bool>>,
    closed: std::rc::Rc<std::cell::Cell<bool>>,
    initializing: std::rc::Rc<std::cell::Cell<bool>>,
    proxy: winit::event_loop::EventLoopProxy<HostUserEvent>,
}

#[cfg(target_arch = "wasm32")]
impl WebHostHandle {
    pub fn dispose(&self) {
        if !self.requested.replace(true) {
            let _ = self.proxy.send_event(HostUserEvent::WebDispose);
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed.get() && !self.initializing.get()
    }
}

/// Mount the existing EUI Web host on a caller-owned canvas. The host never
/// removes that element; it retires its window, surface and event listeners.
#[cfg(target_arch = "wasm32")]
pub fn run_web_app<U: EuiApplication>(
    spec: WindowSpec,
    canvas: web_sys::HtmlCanvasElement,
) -> anyhow::Result<WebHostHandle> {
    web::run_app_with_canvas::<U>(spec, Some(canvas))
}

/// Readiness is terminal after a GPU error, including a late asynchronous error.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WebGpuStartup {
    #[default]
    AwaitingFrame,
    Validating,
    Ready,
    Failed,
}

#[cfg(any(target_arch = "wasm32", test))]
impl WebGpuStartup {
    pub(crate) fn begin_frame(&mut self) -> bool {
        if *self != Self::AwaitingFrame {
            return false;
        }
        *self = Self::Validating;
        true
    }

    pub(crate) fn complete_frame(&mut self, valid: bool) -> bool {
        if !valid {
            *self = Self::Failed;
        }
        if *self != Self::Validating {
            return false;
        }
        *self = Self::Ready;
        true
    }
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn browser_pinch_delta(delta_y: f64, delta_mode: u32) -> Option<f32> {
    let pixels = match delta_mode {
        0 => delta_y,
        1 => delta_y * 16.,
        2 => delta_y * 300.,
        _ => return None,
    };
    (pixels.is_finite() && pixels.abs() > f64::EPSILON)
        .then(|| (-pixels * 0.01).clamp(-0.5, 0.5) as f32)
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn browser_is_macos_host(platform: &str, user_agent: &str) -> bool {
    let platform = platform.to_ascii_lowercase();
    if platform.contains("mac") {
        return true;
    }
    let ua = user_agent.to_ascii_lowercase();
    ua.contains("macintosh") || ua.contains("mac os x")
}

/// 统一识别常见平板触屏浏览器宿主（三星 Galaxy Tab、苹果 iPad、华为 MatePad 及通用触控平板）。
///
/// iPadOS 13+ 默认桌面 UA 会上报 `MacIntel` + `max_touch_points > 1`，这里一并归入平板触屏类。
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn browser_is_tablet_touch_host(
    platform: &str,
    user_agent: &str,
    max_touch_points: u32,
) -> bool {
    let platform = platform.to_ascii_lowercase();
    let ua = user_agent.to_ascii_lowercase();
    if ua.contains("ipad")
        || ua.contains("android")
        || ua.contains("harmonyos")
        || ua.contains("openharmony")
        || ua.contains("arkweb")
        || ua.contains("huawei")
        || ua.contains("hmscore")
        || ua.contains("matepad")
        || ua.contains("samsungbrowser")
        || ua.contains("tablet")
    {
        return true;
    }
    // iPadOS 13+ 桌面模式：platform 为 MacIntel/Macintosh 且支持多点触控。
    if max_touch_points > 1 && (platform.contains("mac") || ua.contains("macintosh")) {
        return true;
    }
    false
}

#[cfg(test)]
mod web_pinch_tests {
    use super::{browser_is_macos_host, browser_is_tablet_touch_host, browser_pinch_delta};

    #[test]
    fn ctrl_wheel_delta_preserves_pinch_direction_and_bounds() {
        assert!((browser_pinch_delta(-10., 0).unwrap() - 0.1).abs() < 1e-6);
        assert!((browser_pinch_delta(10., 0).unwrap() + 0.1).abs() < 1e-6);
        assert_eq!(browser_pinch_delta(-1000., 0), Some(0.5));
        assert_eq!(browser_pinch_delta(f64::NAN, 0), None);
        assert_eq!(browser_pinch_delta(1., 9), None);
    }

    #[test]
    fn browser_host_detection_distinguishes_macos_from_windows_and_linux() {
        assert!(browser_is_macos_host("MacIntel", ""));
        assert!(browser_is_macos_host(
            "",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"
        ));
        assert!(!browser_is_macos_host(
            "Win32",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64)"
        ));
        assert!(!browser_is_macos_host(
            "Linux x86_64",
            "Mozilla/5.0 (X11; Linux x86_64)"
        ));
    }

    #[test]
    fn browser_tablet_detection_unifies_samsung_apple_huawei_tablets() {
        // Samsung Galaxy Tab (Android Chrome / Samsung Internet)
        assert!(browser_is_tablet_touch_host(
            "Linux armv8l",
            "Mozilla/5.0 (Linux; Android 14; SM-X910) AppleWebKit/537.36 Chrome/126.0.0.0 Safari/537.36",
            10
        ));
        assert!(browser_is_tablet_touch_host(
            "Linux aarch64",
            "Mozilla/5.0 (Linux; Android 14; SM-X810) SamsungBrowser/25.0",
            10
        ));
        // Apple iPad (classic UA & iPadOS 13+ desktop UA)
        assert!(browser_is_tablet_touch_host(
            "iPad",
            "Mozilla/5.0 (iPad; CPU OS 17_5 like Mac OS X) AppleWebKit/605.1.15",
            5
        ));
        assert!(browser_is_tablet_touch_host(
            "MacIntel",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15",
            5
        ));
        // Huawei MatePad (HarmonyOS / ArkWeb)
        assert!(browser_is_tablet_touch_host(
            "Linux aarch64",
            "Mozilla/5.0 (Phone; OpenHarmony 5.0) AppleWebKit/537.36 ArkWeb/4.1.6.1",
            10
        ));
        assert!(browser_is_tablet_touch_host(
            "Linux armv8l",
            "Mozilla/5.0 (Linux; Android 12; HarmonyOS; HUAWEI DBY2-W09) AppleWebKit/537.36",
            10
        ));
        // Desktop hosts must remain non-tablet
        assert!(!browser_is_tablet_touch_host(
            "MacIntel",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)",
            0
        ));
        assert!(!browser_is_tablet_touch_host(
            "Win32",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
            0
        ));
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use super::*;

    use wasm_bindgen::{JsCast, closure::Closure};
    use winit::{
        application::ApplicationHandler,
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys, WindowExtWebSys},
        window::{Window, WindowAttributes, WindowId},
    };

    struct WebPinchInput {
        canvas: web_sys::HtmlCanvasElement,
        callback: Closure<dyn FnMut(web_sys::WheelEvent)>,
        delta: Rc<Cell<f32>>,
    }

    impl WebPinchInput {
        fn install(window: &Arc<Window>) -> anyhow::Result<Self> {
            let canvas = window
                .canvas()
                .ok_or_else(|| anyhow::anyhow!("browser canvas missing"))?;
            let delta = Rc::new(Cell::new(0.));
            let queued = Rc::clone(&delta);
            let redraw = Arc::clone(window);
            // Chrome/WebKit encode trackpad pinch as Ctrl+Wheel. winit's Web
            // adapter discards Ctrl and emits only MouseWheel, which Cell treats
            // as pixel pan. Capture it first and emit one semantic pinch instead.
            let callback = Closure::<dyn FnMut(web_sys::WheelEvent)>::new(
                move |event: web_sys::WheelEvent| {
                    if !event.ctrl_key() {
                        return;
                    }
                    event.prevent_default();
                    event.stop_immediate_propagation();
                    if let Some(amount) = browser_pinch_delta(event.delta_y(), event.delta_mode()) {
                        queued.set((queued.get() + amount).clamp(-0.75, 0.75));
                        redraw.request_redraw();
                    }
                },
            );
            canvas
                .add_event_listener_with_callback_and_bool(
                    "wheel",
                    callback.as_ref().unchecked_ref(),
                    true,
                )
                .map_err(|error| anyhow::anyhow!("install browser pinch listener: {error:?}"))?;
            Ok(Self {
                canvas,
                callback,
                delta,
            })
        }

        fn take(&self) -> f32 {
            self.delta.replace(0.)
        }
    }

    impl Drop for WebPinchInput {
        fn drop(&mut self) {
            let _ = self.canvas.remove_event_listener_with_callback_and_bool(
                "wheel",
                self.callback.as_ref().unchecked_ref(),
                true,
            );
        }
    }

    /// 平板浏览器统一触控防护层：
    /// 屏蔽三星/华为/苹果平板浏览器接管双指缩放、下拉刷新、长按原生右键菜单与文本选中，
    /// 确保所有触控事件完整送达 Cell 的统一平板手势识别器。
    struct WebTouchSupport {
        canvas: web_sys::HtmlCanvasElement,
        prevent_default: Closure<dyn FnMut(web_sys::Event)>,
    }

    impl WebTouchSupport {
        const BLOCKED_EVENTS: [&'static str; 4] = [
            "contextmenu",
            "gesturestart",
            "gesturechange",
            "gestureend",
        ];

        fn apply_touch_css(style: &web_sys::CssStyleDeclaration) {
            let _ = style.set_property("touch-action", "none");
            let _ = style.set_property("overscroll-behavior", "none");
            let _ = style.set_property("user-select", "none");
            let _ = style.set_property("-webkit-user-select", "none");
            let _ = style.set_property("-webkit-touch-callout", "none");
        }

        fn install(window: &Arc<Window>) -> anyhow::Result<Self> {
            let canvas = window
                .canvas()
                .ok_or_else(|| anyhow::anyhow!("browser canvas missing"))?;
            Self::apply_touch_css(&canvas.style());
            if let Some(document) = web_sys::window().and_then(|win| win.document()) {
                if let Some(root) = document
                    .document_element()
                    .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
                {
                    Self::apply_touch_css(&root.style());
                }
                if let Some(body) = document.body() {
                    Self::apply_touch_css(&body.style());
                }
            }
            let prevent_default =
                Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
                    event.prevent_default();
                });
            for event_name in Self::BLOCKED_EVENTS {
                canvas
                    .add_event_listener_with_callback_and_bool(
                        event_name,
                        prevent_default.as_ref().unchecked_ref(),
                        true,
                    )
                    .map_err(|error| {
                        anyhow::anyhow!("install browser touch guard '{event_name}': {error:?}")
                    })?;
            }
            Ok(Self {
                canvas,
                prevent_default,
            })
        }
    }

    impl Drop for WebTouchSupport {
        fn drop(&mut self) {
            for event_name in Self::BLOCKED_EVENTS {
                let _ = self.canvas.remove_event_listener_with_callback_and_bool(
                    event_name,
                    self.prevent_default.as_ref().unchecked_ref(),
                    true,
                );
            }
        }
    }

    thread_local! {
        static GPU_STARTUP: RefCell<WebGpuStartup> = RefCell::new(WebGpuStartup::default());
        static CURRENT_HOST: RefCell<(u64, std::rc::Weak<Cell<bool>>)> = RefCell::new((0, std::rc::Weak::new()));
        static HOST_RETIREMENT: RefCell<Option<(std::rc::Weak<Cell<bool>>, std::rc::Weak<Cell<bool>>)>> = const { RefCell::new(None) };
    }

    pub(super) fn install_gpu_error_handler(device: &wgpu::Device) {
        let generation = CURRENT_HOST.with(|slot| slot.borrow().0);
        device.on_uncaptured_error(Arc::new(move |error| {
            // A late device callback must not overwrite a replacement host's
            // startup state or report a retired application's failure.
            let active = CURRENT_HOST.with(|slot| {
                let current = slot.borrow();
                current.0 == generation
                    && current.1.upgrade().is_some_and(|disposed| !disposed.get())
            });
            if active {
                show_runtime_error(&format!("GPU error: {error}"));
            }
        }));
    }

    struct WebHost<U: EuiApplication> {
        spec: WindowSpec,
        state: Rc<RefCell<Option<HostState<'static, U>>>>,
        scheduler: FrameScheduler,
        initializing: bool,
        pinch: Option<WebPinchInput>,
        touch_support: Option<WebTouchSupport>,
        file_drop: Option<crate::web_file_drop::WebFileDrop>,
        proxy: winit::event_loop::EventLoopProxy<HostUserEvent>,
        application_work: PendingApplicationWork,
        canvas: Option<web_sys::HtmlCanvasElement>,
        disposed: Rc<Cell<bool>>,
        close_requested: Rc<Cell<bool>>,
        closed: Rc<Cell<bool>>,
        init_pending: Rc<Cell<bool>>,
    }

    impl<U: EuiApplication> WebHost<U> {
        fn try_exit(&mut self, event_loop: &ActiveEventLoop) -> bool {
            if !self.close_requested.get() {
                return false;
            }
            // An initializing candidate may own accepted application work.
            // Its completion will notify this same loop before close is retried.
            if self.init_pending.get() && self.state.borrow().is_none() {
                return false;
            }
            if let Some(state) = self.state.borrow_mut().as_mut()
                && !state.app.can_close_host_window()
            {
                return false;
            }
            self.disposed.set(true);
            event_loop.exit();
            true
        }
    }

    impl<U: EuiApplication> ApplicationHandler<HostUserEvent> for WebHost<U> {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.try_exit(event_loop) {
                return;
            }
            if let Some(state) = self.state.borrow_mut().as_mut() {
                if request_redraw_on_resume(self.scheduler.set_suspended(false), || {
                    state.window.request_redraw()
                }) {
                    state.reset_frame_clock();
                }
                return;
            }
            if self.initializing {
                return;
            }
            self.initializing = true;
            if let Some(browser) = web_sys::window() {
                let navigator = browser.navigator();
                let platform = navigator.platform().unwrap_or_default();
                let user_agent = navigator.user_agent().unwrap_or_default();
                let max_touch_points = navigator.max_touch_points().max(0) as u32;
                let is_tablet_touch =
                    browser_is_tablet_touch_host(&platform, &user_agent, max_touch_points);
                input::set_tablet_touch_host(is_tablet_touch);
                input::set_macos_host(
                    !is_tablet_touch && browser_is_macos_host(&platform, &user_agent),
                );
            }
            set_startup_status("WASM started · creating browser canvas…");

            let attributes = WindowAttributes::default()
                .with_title(&self.spec.title)
                .with_inner_size(LogicalSize::new(
                    self.spec.initial_size.0,
                    self.spec.initial_size.1,
                ))
                .with_min_inner_size(LogicalSize::new(self.spec.min_size.0, self.spec.min_size.1))
                .with_append(self.canvas.is_none())
                .with_canvas(self.canvas.clone());
            let window = Arc::new(
                event_loop
                    .create_window(attributes)
                    .expect("create EUI browser canvas"),
            );
            self.pinch = match WebPinchInput::install(&window) {
                Ok(pinch) => Some(pinch),
                Err(error) => {
                    log::warn!("browser pinch input unavailable: {error}");
                    None
                }
            };
            self.touch_support = match WebTouchSupport::install(&window) {
                Ok(support) => Some(support),
                Err(error) => {
                    log::warn!("browser touch support unavailable: {error}");
                    None
                }
            };
            if U::web_file_drop_enabled() {
                match crate::web_file_drop::WebFileDrop::install(&window, Rc::downgrade(&self.state)) {
                    Ok(input) => self.file_drop = Some(input),
                    Err(error) => log::warn!("browser file drop unavailable: {error}"),
                }
            }
            window.set_ime_allowed(true);
            if let Some(size) = browser_canvas_physical_size(&window, window.scale_factor()) {
                let _ = window.request_inner_size(size);
            }

            let slot = Rc::clone(&self.state);
            let clear_color = self.spec.clear_color;
            let app_name = self.spec.effective_app_name().to_owned();
            let wake = application_waker(self.proxy.clone(), window.id());
            let disposed = Rc::clone(&self.disposed);
            let init_pending = Rc::clone(&self.init_pending);
            let close_requested = Rc::clone(&self.close_requested);
            let close_proxy = self.proxy.clone();
            init_pending.set(true);
            set_startup_status("Initializing graphics · selecting browser GPU backend…");
            wasm_bindgen_futures::spawn_local(async move {
                if disposed.get() {
                    init_pending.set(false);
                    return;
                }
                match HostState::<U>::new(
                    Arc::clone(&window),
                    clear_color,
                    WindowTitleBarStyle::System,
                )
                .await
                {
                    Ok(mut state) => {
                        if disposed.get() {
                            state.app.can_close_host_window();
                            drop(state);
                            init_pending.set(false);
                            return;
                        }
                        install_gpu_error_handler(state.bootstrap.context.device());
                        // Completion-only producers need the same owner-scoped
                        // Host notification as Native; queue retirement alone
                        // cannot advance a sleeping application batch.
                        state.app.set_host_waker(wake);
                        let size = browser_canvas_physical_size(&window, window.scale_factor())
                            .unwrap_or_else(|| window.inner_size());
                        let _ = window.request_inner_size(size);
                        state.resize(size);
                        set_startup_status(&format!(
                            "GPU ready ({:?}, {}×{}) · waiting for first frame…",
                            state.bootstrap.adapter_info.backend, size.width, size.height
                        ));
                        *slot.borrow_mut() = Some(state);
                        // Publish the initialized host before requesting the
                        // first browser frame. A redraw can be delivered
                        // synchronously by the Web event loop; requesting it
                        // while the slot is still empty loses the only wakeup
                        // and leaves a dirty-only application on a blank
                        // canvas.
                        window.request_redraw();
                    }
                    Err(error) => {
                        if !disposed.get() {
                            log::error!("failed to initialize EUI browser host: {error}");
                            show_startup_error(&app_name, &error);
                        }
                    }
                }
                init_pending.set(false);
                if close_requested.get() {
                    let _ = close_proxy.send_event(HostUserEvent::WebDispose);
                }
            });
        }

        fn new_events(&mut self, _event_loop: &ActiveEventLoop, _cause: winit::event::StartCause) {
            self.application_work.begin_turn();
        }
        fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HostUserEvent) {
            if matches!(event, HostUserEvent::WebDispose) {
                self.close_requested.set(true);
            }
            if self.try_exit(event_loop) {
                return;
            }
            let mut slot = self.state.borrow_mut();
            let Some(state) = slot.as_mut() else {
                return;
            };
            match event {
                HostUserEvent::ApplicationWork(window_id) => {
                    if self.application_work.notify(state.window.id(), window_id) {
                        // winit Web prefetches UserEvents after AboutToWait.
                        // Override its already-selected idle flow, without
                        // servicing again or depending on a redraw/RAF.
                        event_loop.set_control_flow(deferred_application_work_flow());
                    }
                }
                HostUserEvent::WebDispose => {}
            }
        }

        fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
            if let Some(state) = self.state.borrow_mut().as_mut() {
                state.app.gpu_surface_unavailable();
            }
            self.scheduler.set_suspended(true);
        }

        fn window_event(
            &mut self,
            event_loop: &ActiveEventLoop,
            window_id: WindowId,
            event: WindowEvent,
        ) {
            if self.try_exit(event_loop) {
                return;
            }
            let mut slot = self.state.borrow_mut();
            let Some(state) = slot.as_mut() else {
                return;
            };
            if state.window.id() != window_id {
                return;
            }

            let activity = self.scheduler.handle_window_event(&event);
            if activity == ActivityTransition::Paused {
                state.app.gpu_surface_unavailable();
            }
            if request_redraw_on_resume(activity, || state.window.request_redraw()) {
                state.reset_frame_clock();
            }
            trace_window_event(&state.window, &event, &self.scheduler);
            state.collect_input(&event);
            if matches!(event, WindowEvent::RedrawRequested)
                && let Some(amount) = self.pinch.as_ref().map(WebPinchInput::take)
                && amount != 0.
            {
                state
                    .input
                    .handle_input_event(input::InputEvent::TouchpadPinch(amount));
            }
            if window_event_needs_ui_frame(&event) {
                state.window.request_redraw();
            }
            match event {
                WindowEvent::CloseRequested => self.close_requested.set(true),
                WindowEvent::Resized(size) => {
                    // CSS geometry owns the Web logical viewport. A trailing
                    // device-pixel resize notification must not restore the
                    // previous backing dimensions after a DPR-only change.
                    let size = if size.width > 0 && size.height > 0 {
                        browser_canvas_physical_size(&state.window, state.window.scale_factor())
                            .unwrap_or(size)
                    } else {
                        size
                    };
                    state.resize(size);
                }
                WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                    let size = browser_canvas_physical_size(&state.window, scale_factor)
                        .unwrap_or_else(|| state.window.inner_size());
                    // CSS geometry belongs to the browser. Writing it back from
                    // a ResizeObserver-driven scale callback makes winit notify
                    // its observer again, including fractional-DPR rounding
                    // differences. Only update the backing buffer and viewport;
                    // trailing Resized is reconciled against the same CSS box.
                    state.resize(size);
                }
                WindowEvent::RedrawRequested => {
                    if self.scheduler.is_active() {
                        state.advance_frame();
                    }
                    if self.scheduler.is_active() {
                        if GPU_STARTUP.with(|startup| *startup.borrow() == WebGpuStartup::Failed) {
                            return;
                        }
                        let validation = GPU_STARTUP
                            .with(|startup| startup.borrow_mut().begin_frame())
                            .then(|| {
                                state
                                    .bootstrap
                                    .context
                                    .device()
                                    .push_error_scope(wgpu::ErrorFilter::Validation)
                            });
                        let rendered = state.render();
                        // Pop synchronously before yielding: scopes must never remain stacked
                        // across unrelated browser tasks or RefCell host borrows.
                        if let Some(validation) = validation {
                            let result = validation.pop();
                            let submitted = rendered.is_ok();
                            let disposed = Rc::clone(&self.disposed);
                            wasm_bindgen_futures::spawn_local(async move {
                                let error = result.await;
                                if disposed.get() {
                                    return;
                                }
                                if let Some(error) = error {
                                    show_runtime_error(&format!(
                                        "First frame GPU validation failed: {error}"
                                    ));
                                } else if submitted {
                                    if GPU_STARTUP
                                        .with(|startup| startup.borrow_mut().complete_frame(true))
                                    {
                                        clear_startup_status();
                                    }
                                } else {
                                    GPU_STARTUP.with(|startup| {
                                        if *startup.borrow() == WebGpuStartup::Validating {
                                            *startup.borrow_mut() = WebGpuStartup::AwaitingFrame;
                                        }
                                    });
                                }
                            });
                        }
                        match rendered {
                            Ok(stats) => {
                                publish_render_diagnostics(state, stats);
                                // First-frame readiness is published by its asynchronous
                                // validation completion, not by CPU submission alone.
                                self.scheduler.set_frame_policy(state.app.frame_policy());
                                self.scheduler
                                    .set_continuous_redraw(state.animations_active);
                            }
                            Err(HostRenderError::Font) => {
                                self.scheduler.set_frame_policy(FramePolicy::Dirty);
                                self.scheduler.set_continuous_redraw(false);
                            }
                            Err(HostRenderError::SurfaceRepaint) => {}
                            Err(HostRenderError::Resources(error)) => {
                                if state.gpu_submission_deferred {
                                    // A tracked in-flight frame owns the retry wake. This is
                                    // normal bounded backpressure, not a terminal GPU failure.
                                    log::debug!("GPU frame submission deferred: {error}");
                                } else {
                                    log::error!("GPU frame submission rejected: {error}");
                                    show_runtime_error(&format!(
                                        "GPU frame submission rejected: {error}"
                                    ));
                                }
                            }
                            Err(HostRenderError::Surface(error)) => {
                                match surface_error_action(&error) {
                                    SurfaceErrorAction::Reconfigure => {
                                        state.reconfigure_surface();
                                        retry_occluded_surface(&mut self.scheduler);
                                    }
                                    SurfaceErrorAction::SkipFrame => {}
                                    SurfaceErrorAction::PauseUntilVisible => {
                                        retry_occluded_surface(&mut self.scheduler)
                                    }
                                    SurfaceErrorAction::Report => {
                                        log::error!("render error: {error:?}");
                                        show_runtime_error(&format!("render error: {error:?}"));
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            if self.try_exit(event_loop) {
                return;
            }
            let ready = self.application_work.take();
            let mut pending_touch_long_press = false;
            if let Some(state) = self.state.borrow_mut().as_mut() {
                for notified in ready {
                    if application_work_requires_frame(&mut state.app, state.window.id(), notified)
                    {
                        state.advance_frame();
                        state.window.request_redraw();
                    }
                }
                // Callback wakes allow host-thread retirement of !Send staging handles even
                // while runtime playback is paused. Readiness gets one redraw, not a busy loop.
                state.collect_resource_completions(self.scheduler.is_active());
                state.retry_deferred_gpu_frame(self.scheduler.is_active());
                self.scheduler.request_redraw_if_due(&state.window);
                if state.input.has_pending_touch_long_press() {
                    pending_touch_long_press = true;
                    state.window.request_redraw();
                }
            }
            if self.try_exit(event_loop) {
                return;
            }
            // Browser event loops do not reliably wake a suspended wasm task
            // for `WaitUntil` deadlines. Polling here is implemented by winit
            // through the browser animation-frame loop; the scheduler above
            // still gates actual redraw requests to the selected fixed rate.
            // A truly idle dirty-only policy keeps using `Wait`.
            let control_flow = if pending_touch_long_press {
                ControlFlow::Poll
            } else {
                match self.scheduler.control_flow() {
                    ControlFlow::Wait => ControlFlow::Wait,
                    ControlFlow::Poll | ControlFlow::WaitUntil(_) => ControlFlow::Poll,
                }
            };
            event_loop.set_control_flow(control_flow);
        }

        fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
            self.disposed.set(true);
            self.pinch = None;
            self.touch_support = None;
            self.file_drop = None;
            if let Some(mut state) = self.state.borrow_mut().take() {
                state.app.can_close_host_window();
                state.app.gpu_surface_unavailable();
                // Application-owned external images are retired by its stop
                // path. Dropping the host releases the surface and listeners;
                // submitted work retains its own wgpu references until done.
            }
            self.closed.set(true);
        }
    }

    fn browser_canvas_physical_size(window: &Window, scale: f64) -> Option<PhysicalSize<u32>> {
        let canvas = window.canvas()?;
        let browser = web_sys::window();
        let viewport_width = browser
            .as_ref()
            .and_then(|browser| browser.inner_width().ok())
            .and_then(|width| width.as_f64())
            .unwrap_or(1.0);
        let viewport_height = browser
            .as_ref()
            .and_then(|browser| browser.inner_height().ok())
            .and_then(|height| height.as_f64())
            .unwrap_or(1.0);
        let logical_width = if canvas.client_width() > 1 {
            f64::from(canvas.client_width())
        } else {
            viewport_width
        };
        let logical_height = if canvas.client_height() > 1 {
            f64::from(canvas.client_height())
        } else {
            viewport_height
        };
        Some(physical_size_for_css_size(
            LogicalSize::new(logical_width, logical_height),
            scale,
        ))
    }

    fn show_startup_error(app_name: &str, error: &anyhow::Error) {
        show_runtime_error(&format!(
            "{app_name} Web initialization failed\n\n{error}\n\n\
             This browser must support WebGPU or WebGL2."
        ));
    }

    fn publish_render_diagnostics<U: EuiApplication>(
        state: &HostState<'_, U>,
        stats: HostFrameStats,
    ) {
        let Some(body) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.body())
        else {
            return;
        };
        for (name, value) in [
            (
                "data-eui-backend",
                format!("{:?}", state.bootstrap.adapter_info.backend),
            ),
            (
                "data-eui-surface-format",
                format!("{:?}", state.bootstrap.config.format),
            ),
            (
                "data-eui-alpha-mode",
                format!("{:?}", state.bootstrap.config.alpha_mode),
            ),
            ("data-eui-draw-calls", stats.ui.draw_calls.to_string()),
            ("data-eui-vertices", stats.ui.vertices.to_string()),
            ("data-eui-indices", stats.ui.indices.to_string()),
            (
                "data-eui-early-z-opaque-quads",
                stats.ui.early_z.opaque_quad_count.to_string(),
            ),
            (
                "data-eui-early-z-transparent-indices",
                stats.ui.early_z.transparent_index_count.to_string(),
            ),
            (
                "data-eui-early-z-clipped-opaque",
                stats.ui.early_z.fully_clipped_opaque_quads.to_string(),
            ),
            (
                "data-eui-surfaces",
                stats.ui.early_z.surface_count.to_string(),
            ),
            (
                "data-eui-border-beams",
                stats.ui.early_z.border_beam_count.to_string(),
            ),
            (
                "data-eui-resource-cpu-prepared",
                stats.resources.cpu_prepared_bytes.to_string(),
            ),
            (
                "data-eui-resource-dynamic-upload-reserved",
                stats.resources.dynamic_upload_reserved_bytes.to_string(),
            ),
            (
                "data-eui-resource-upload-staging",
                stats.resources.scheduled_upload_bytes.to_string(),
            ),
            (
                "data-eui-resource-upload-payload",
                stats.resources.scheduled_payload_bytes.to_string(),
            ),
            (
                "data-eui-logical-size",
                format!("{}x{}", state.logical_size.x, state.logical_size.y),
            ),
            (
                "data-eui-physical-size",
                format!(
                    "{}x{}",
                    state.physical_size.width, state.physical_size.height
                ),
            ),
            (
                "data-eui-user-agent",
                web_sys::window()
                    .and_then(|window| window.navigator().user_agent().ok())
                    .unwrap_or_else(|| "unknown".to_owned()),
            ),
        ] {
            let _ = body.set_attribute(name, &value);
        }
    }

    pub(crate) fn set_startup_status(message: &str) {
        if GPU_STARTUP.with(|startup| *startup.borrow() == WebGpuStartup::Failed) {
            return;
        }
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        if let Some(status) = document.get_element_by_id("workbench-startup-status") {
            if let Some(text) = document.get_element_by_id("workbench-startup-status-text") {
                let (stage, localized) = if message.starts_with("WASM started") {
                    ("wasm", "正在点亮思维引擎")
                } else if message.starts_with("Initializing graphics") {
                    ("graphics", "正在铺开星图")
                } else if message.starts_with("UI 字体准备失败") {
                    if let Some(body) = document.body() {
                        let _ = body.remove_attribute("data-eui-ready");
                    }
                    ("font-error", "字体准备失败")
                } else if message.starts_with("GPU ready") {
                    ("workspace", "正在打开你的小天地")
                } else {
                    ("wasm", "正在唤醒 Cell")
                };
                let _ = status.set_attribute("data-stage", stage);
                text.set_text_content(Some(localized));
                if let Some(detail) = document.get_element_by_id("workbench-startup-status-detail")
                {
                    detail.set_text_content(Some(message));
                }
            } else {
                status.set_text_content(Some(message));
            }
        }
    }

    pub(crate) fn clear_startup_status() {
        if !GPU_STARTUP.with(|startup| *startup.borrow() == WebGpuStartup::Ready) {
            return;
        }
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        if document
            .get_element_by_id("workbench-startup-error")
            .is_some()
        {
            return;
        }
        if let Some(status) = document.get_element_by_id("workbench-startup-status") {
            if status.get_attribute("data-stage").as_deref() == Some("error") {
                return;
            }
            if document
                .get_element_by_id("workbench-startup-status-text")
                .is_some()
            {
                let _ = status.set_attribute("data-stage", "ready");
                if let Some(body) = document.body() {
                    let _ = body.set_attribute("data-eui-ready", "true");
                }
            } else {
                status.remove();
            }
        }
    }

    fn show_runtime_error(message: &str) {
        GPU_STARTUP.with(|startup| *startup.borrow_mut() = WebGpuStartup::Failed);
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        if let Some(body) = document.body() {
            let _ = body.remove_attribute("data-eui-ready");
        }
        if document
            .get_element_by_id("workbench-startup-error")
            .is_some()
        {
            return;
        }
        if let Some(status) = document.get_element_by_id("workbench-startup-status")
            && let Some(text) = document.get_element_by_id("workbench-startup-status-text")
        {
            let _ = status.set_attribute("data-stage", "error");
            text.set_text_content(Some("这次没有顺利点火"));
            if let Some(detail) = document.get_element_by_id("workbench-startup-status-detail") {
                detail.set_text_content(Some("ERROR · STARTUP DIAGNOSTICS AVAILABLE"));
            }
        }
        let Ok(panel) = document.create_element("pre") else {
            return;
        };
        panel.set_id("workbench-startup-error");
        let _ = panel.set_attribute(
            "style",
            "position:fixed;inset:24px;margin:0;padding:18px;border:1px solid #5b6575;\
             border-radius:6px;background:#171a21;color:#d7dde8;white-space:pre-wrap;\
             font:13px/1.5 ui-monospace,monospace;z-index:9999",
        );
        panel.set_text_content(Some(message));
        if let Some(body) = document.body() {
            let _ = body.append_child(&panel);
        }
    }

    pub(super) fn run_app<U: EuiApplication>(spec: WindowSpec) -> anyhow::Result<()> {
        run_app_with_canvas::<U>(spec, None).map(|_| ())
    }

    pub(super) fn run_app_with_canvas<U: EuiApplication>(
        spec: WindowSpec,
        canvas: Option<web_sys::HtmlCanvasElement>,
    ) -> anyhow::Result<WebHostHandle> {
        let busy = HOST_RETIREMENT.with(|slot| {
            slot.borrow().as_ref().is_some_and(|(closed, pending)| {
                closed.upgrade().is_some_and(|closed| !closed.get())
                    || pending.upgrade().is_some_and(|pending| pending.get())
            })
        });
        anyhow::ensure!(!busy, "a browser EUI host is still active or retiring");
        console_log::init_with_level(log::Level::Info).ok();
        let event_loop = EventLoop::<HostUserEvent>::with_user_event().build()?;
        let proxy = event_loop.create_proxy();
        let disposed = Rc::new(Cell::new(false));
        let close_requested = Rc::new(Cell::new(false));
        let closed = Rc::new(Cell::new(false));
        let init_pending = Rc::new(Cell::new(false));
        HOST_RETIREMENT.with(|slot| {
            *slot.borrow_mut() = Some((Rc::downgrade(&closed), Rc::downgrade(&init_pending)));
        });
        CURRENT_HOST.with(|slot| {
            let mut current = slot.borrow_mut();
            current.0 = current
                .0
                .checked_add(1)
                .expect("browser host generation exhausted");
            current.1 = Rc::downgrade(&disposed);
        });
        GPU_STARTUP.with(|slot| *slot.borrow_mut() = WebGpuStartup::default());
        let handle = WebHostHandle {
            requested: Rc::clone(&close_requested),
            closed: Rc::clone(&closed),
            initializing: Rc::clone(&init_pending),
            proxy: proxy.clone(),
        };
        event_loop.spawn_app(WebHost::<U> {
            spec,
            state: Rc::new(RefCell::new(None)),
            scheduler: FrameScheduler::default(),
            initializing: false,
            pinch: None,
            touch_support: None,
            file_drop: None,
            proxy,
            application_work: PendingApplicationWork::default(),
            canvas,
            disposed,
            close_requested,
            closed,
            init_pending,
        });
        Ok(handle)
    }
}
