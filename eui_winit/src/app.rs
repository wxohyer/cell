//! Core EUI host application traits, window specifications, and frame contracts.

use std::sync::Arc;

use eui::{SharedUiMesh, UiFrame, UiRuntime};
use input::{InputConfig, InputFrame, UiInputFrame};
use math::Vec2;
use render::core::frame_resources::{
    FrameDemand, FrameResourceBudget, FrameResourceLimits, FrameResourceStats,
};
use render::{FramePolicy, UiDebugMode, UiRenderStats};
use wgpu::Color;

#[cfg(not(target_arch = "wasm32"))]
use crate::native_loop::merge_control_flow;
use crate::platform::PlatformCapabilities;

/// One command in a platform application menu.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeMenuItem {
    pub command: String,
    pub title: String,
    pub enabled: bool,
    pub accelerator: Option<String>,
    pub children: Option<Vec<NativeMenuItem>>,
}

impl NativeMenuItem {
    pub fn new(command: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            title: title.into(),
            enabled: true,
            accelerator: None,
            children: None,
        }
    }

    pub fn submenu(
        title: impl Into<String>,
        items: impl IntoIterator<Item = NativeMenuItem>,
    ) -> Self {
        let mut item = Self::new("", title);
        item.children = Some(items.into_iter().collect());
        item
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn with_accelerator(mut self, accelerator: impl Into<String>) -> Self {
        self.accelerator = Some(accelerator.into());
        self
    }
}

/// A named group in the platform application menu bar.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeMenuGroup {
    pub title: String,
    pub items: Vec<NativeMenuItem>,
}

impl NativeMenuGroup {
    pub fn new(title: impl Into<String>, items: impl IntoIterator<Item = NativeMenuItem>) -> Self {
        Self {
            title: title.into(),
            items: items.into_iter().collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum HostUserEvent {
    #[cfg(target_os = "macos")]
    NativeMenu(String),
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    Accessibility(winit::window::WindowId),
    ApplicationWork(winit::window::WindowId),
    // Just wake AboutToWait. The host rechecks admission before requesting redraw.
    #[cfg(not(target_arch = "wasm32"))]
    GpuProgress,
    #[cfg(target_arch = "wasm32")]
    WebDispose,
}

/// Background producers only wake the owning Host; application work runs at its safe point.
pub type HostWaker = Arc<dyn Fn() + Send + Sync + 'static>;

/// A non-owning attachment to the exact window that hosts this application.
#[cfg(not(target_arch = "wasm32"))]
pub type NativeHostWindow = std::sync::Weak<winit::window::Window>;

pub(crate) fn application_waker(
    proxy: winit::event_loop::EventLoopProxy<HostUserEvent>,
    id: winit::window::WindowId,
) -> HostWaker {
    Arc::new(move || {
        let _ = proxy.send_event(HostUserEvent::ApplicationWork(id));
    })
}

/// Work received during a proxy drain is only marked. AboutToWait takes one
/// snapshot before any App callback; self-wakes cannot extend that snapshot.
#[derive(Default)]
pub(crate) struct PendingApplicationWork {
    windows: std::collections::HashSet<winit::window::WindowId>,
    taken_this_turn: bool,
}
impl PendingApplicationWork {
    pub(crate) fn begin_turn(&mut self) {
        self.taken_this_turn = false;
    }
    /// Returns true only when this work needs a subsequent platform turn.
    pub(crate) fn notify(
        &mut self,
        owner: winit::window::WindowId,
        notified: winit::window::WindowId,
    ) -> bool {
        if owner != notified {
            return false;
        }
        self.windows.insert(owner);
        self.taken_this_turn
    }
    pub(crate) fn take(&mut self) -> Vec<winit::window::WindowId> {
        if std::mem::replace(&mut self.taken_this_turn, true) {
            return Vec::new();
        }
        self.windows.drain().collect()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn preserve_queued_turn(
        &self,
        flow: winit::event_loop::ControlFlow,
    ) -> winit::event_loop::ControlFlow {
        if self.windows.is_empty() {
            flow
        } else {
            // A second native before-wait callback may arrive without NewEvents.
            // Its guarded take must not erase the next-turn wake selected by a
            // late proxy notification. Keep the queue for one platform yield.
            merge_control_flow(flow, deferred_application_work_flow())
        }
    }
    #[cfg(any(not(target_arch = "wasm32"), test))]
    pub(crate) fn forget(&mut self, owner: winit::window::WindowId) {
        self.windows.remove(&owner);
    }
}
pub(crate) fn deferred_application_work_flow() -> winit::event_loop::ControlFlow {
    // A platform yield, not a simulation delta or a duration-based fairness guess.
    winit::event_loop::ControlFlow::wait_duration(std::time::Duration::ZERO)
}

pub(crate) fn application_work_requires_frame<U: EuiApplication>(
    app: &mut U,
    owner: winit::window::WindowId,
    notified: winit::window::WindowId,
) -> bool {
    owner == notified && app.service_host_work()
}

/// How the platform title bar composes with the EUI content surface.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowTitleBarStyle {
    /// Uses the platform title bar above the EUI content area.
    #[default]
    System,
    /// Extends EUI content behind a transparent platform title bar.
    ///
    /// macOS keeps its native traffic-light buttons, dragging, shadow, and
    /// fullscreen behavior. Other platforms currently fall back to `System`.
    Overlay,
}

/// Window and surface presentation settings owned by the platform host.
#[derive(Clone, Debug)]
pub struct WindowSpec {
    pub title: String,
    pub app_name: Option<String>,
    pub initial_size: (u32, u32),
    pub min_size: (u32, u32),
    pub position: Option<(i32, i32)>,
    pub title_bar_style: WindowTitleBarStyle,
    pub clear_color: Color,
    pub(crate) window_icon: Option<winit::window::Icon>,
}

impl WindowSpec {
    pub fn new(title: impl Into<String>, initial_size: (u32, u32)) -> Self {
        Self {
            title: title.into(),
            app_name: None,
            initial_size,
            min_size: (640, 480),
            position: None,
            title_bar_style: WindowTitleBarStyle::System,
            window_icon: None,
            clear_color: Color {
                r: 0.035,
                g: 0.05,
                b: 0.075,
                a: 1.0,
            },
        }
    }

    /// Sets the application display name used in native menus and startup diagnostics.
    pub fn with_app_name(mut self, name: impl Into<String>) -> Self {
        self.app_name = Some(name.into());
        self
    }

    /// Returns the effective application display name, falling back to the window title.
    pub fn effective_app_name(&self) -> &str {
        if let Some(name) = self.app_name.as_deref().map(str::trim)
            && !name.is_empty()
        {
            return name;
        }
        let title = self.title.trim();
        if !title.is_empty() {
            return title;
        }
        "Cell Workbench"
    }

    /// Sets a desktop window icon from unpremultiplied RGBA8 pixels.
    ///
    /// Windows and Linux use this icon where supported by the window manager.
    /// macOS uses its application bundle icon; Web uses the page favicon.
    pub fn with_icon_rgba(
        mut self,
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    ) -> Result<Self, winit::window::BadIcon> {
        self.window_icon = Some(winit::window::Icon::from_rgba(rgba, width, height)?);
        Ok(self)
    }

    pub fn with_min_size(mut self, width: u32, height: u32) -> Self {
        self.min_size = (width, height);
        self
    }

    pub fn with_position(mut self, x: i32, y: i32) -> Self {
        self.position = Some((x, y));
        self
    }

    /// Lets EUI use the platform title-bar area while preserving native
    /// window controls where the platform supports this mode.
    pub fn with_title_bar_overlay(mut self) -> Self {
        self.title_bar_style = WindowTitleBarStyle::Overlay;
        self
    }

    pub fn with_clear_color(mut self, color: Color) -> Self {
        self.clear_color = color;
        self
    }

    /// Resolves a requested title-bar mode against implemented host support.
    pub fn effective_title_bar_style(&self) -> WindowTitleBarStyle {
        self.title_bar_style_for(PlatformCapabilities::current())
    }

    pub(crate) fn title_bar_style_for(
        &self,
        capabilities: PlatformCapabilities,
    ) -> WindowTitleBarStyle {
        if self.title_bar_style == WindowTitleBarStyle::Overlay
            && !capabilities.supports_title_bar_overlay()
        {
            WindowTitleBarStyle::System
        } else {
            self.title_bar_style
        }
    }
}

/// Mesh generated by an EUI application after it has consumed widget events.
pub struct FrameOutput {
    pub mesh: SharedUiMesh,
    /// Optional overlay mesh emitted separately when split-mesh mode is enabled.
    pub overlay_mesh: Option<SharedUiMesh>,
    pub mesh_changed: bool,
}

/// A completed platform frame as observed by the shared EUI host.
///
/// The application receives this after presentation, so the render counters
/// describe work that was actually submitted. GPU execution time is outside
/// the scope of this snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HostFrameStats {
    pub frame_interval_ms: f64,
    pub cpu_frame_ms: f64,
    pub ui: UiRenderStats,
    /// Shared cooperating 3D producers; UI upload counters above remain independent.
    pub resources: FrameResourceStats,
}

/// Application-owned hit testing for platform window chrome behavior.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowChromeHitTest {
    /// The point belongs to normal application content.
    #[default]
    Client,
    /// Retained content within a native overlay title bar. Native title-bar
    /// double-click zoom must not run underneath these controls.
    InteractiveTitleBar,
    /// The point belongs to non-interactive title-bar chrome.
    DragRegion,
}

impl FrameOutput {
    pub fn new(mesh: impl Into<SharedUiMesh>, mesh_changed: bool) -> Self {
        Self {
            mesh: mesh.into(),
            overlay_mesh: None,
            mesh_changed,
        }
    }

    pub fn with_overlay(
        mesh: impl Into<SharedUiMesh>,
        overlay_mesh: Option<SharedUiMesh>,
        mesh_changed: bool,
    ) -> Self {
        Self {
            mesh: mesh.into(),
            overlay_mesh,
            mesh_changed,
        }
    }
}

pub(crate) fn drain_external_image_retirements(
    app: &mut impl EuiApplication,
    images: &mut render::ui::external_image::ExternalImageRegistry,
) {
    app.retire_external_images(images);
}

/// A GPU frame being prepared by the host, before UI composition.
/// Web surface acquisition follows preparation; Native acquires before producers.
///
/// Producers write display-transformed premultiplied color into registered
/// external image targets. They append commands here; the host submits the
/// shared encoder once after UI composition and then presents the surface.
/// Encoding does not guarantee submission: surface acquisition or final resource
/// admission can still fail. Producers must retire unsubmitted encoder work.
/// This callback is never invoked for accessibility-only UI updates.
/// Resources belong to this window's device; recreate them if it changes.
pub struct UiGpuFrame<'a> {
    pub context: &'a render::core::context::RenderContext<'a>,
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Resources referenced by this encoder remain pinned until its tracked submission completes.
    pub pins: &'a mut render::core::resource_budget::FramePins,
    pub images: &'a mut render::ui::external_image::ExternalImageRegistry,
    /// All view producers share this frame's CPU packing and dynamic/upload allowance.
    /// Reserve dynamic bytes before writing; only the host pumps queued uploads after this callback.
    pub resources: &'a mut FrameResourceBudget,
    pub logical_size: Vec2,
    pub physical_size: (u32, u32),
    pub scale_factor: f32,
}

/// GPU consumer phase after UI surface producers have encoded in the same frame.
pub struct UiSurfaceGpuFrame<'a> {
    pub frame: UiGpuFrame<'a>,
    pub(crate) surfaces: &'a render::ui::surface_cache::UiSurfaceCache,
    pub(crate) surface_targets: &'a render::ui::target_pool::UiTargetPool,
}

impl UiSurfaceGpuFrame<'_> {
    /// Exact generation already submitted, or produced earlier in this encoder.
    /// It remains leased through the tracked submission.
    pub fn ui_surface(
        &mut self,
        image: eui::ExternalImageId,
        generation: u64,
    ) -> Result<
        Option<Arc<render::ui::external_image::ExternalImageTarget>>,
        render::core::resource_budget::ResourceBudgetError,
    > {
        let target = self
            .surfaces
            .frame_output(self.surface_targets, image, generation);
        if let Some(target) = target {
            target.pin_frame(self.frame.pins)?;
        }
        Ok(target.cloned())
    }
}

pub(crate) fn accessibility_changed(hint: Option<bool>, mesh_changed: bool) -> bool {
    hint.unwrap_or(mesh_changed)
}

/// Raw RGBA8 pixels captured from one presented host frame.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct HostScreenshotPixels {
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub rgba8: Vec<u8>,
}

/// One-shot host frame screenshot request owned by the application.
#[cfg(not(target_arch = "wasm32"))]
pub struct HostScreenshotRequest {
    pub on_complete: Box<dyn FnOnce(Result<HostScreenshotPixels, String>) + Send + 'static>,
}

/// Application contract for the shared EUI host.
///
/// Raw `WindowEvent` values intentionally do not cross this boundary. Apps
/// that need semantic shortcuts or gestures declare an [`InputConfig`] and
/// consume the resulting [`InputFrame`] in [`Self::process_input`].
pub trait EuiApplication: 'static {
    /// Whether to attach the native accessibility adapter to this application's windows.
    /// Evaluated at window startup. Enabled by default.
    fn native_accessibility_enabled() -> bool {
        true
    }

    /// Whether native accessibility publication and action dispatch are currently active.
    /// Evaluated dynamically per frame without restarting the application.
    fn native_accessibility_active(&self) -> bool {
        Self::native_accessibility_enabled()
    }

    fn init() -> Self
    where
        Self: Sized;

    fn runtime(&self) -> &UiRuntime;

    fn runtime_mut(&mut self) -> &mut UiRuntime;

    /// The platform accessibility surface may come from an embedded running
    /// scene rather than the application's status/control UiRuntime.
    fn accessibility_tree(&self) -> Option<eui::SemanticsNode> {
        self.runtime().scene().semantics_tree()
    }

    /// Optional semantic-change hint independent from paint mesh rebuilding.
    /// None preserves the existing mesh_changed policy. A paint cache without a
    /// complete semantics stamp must return Some(true), including on paint hits.
    fn accessibility_update_hint(&self) -> Option<bool> {
        None
    }

    /// Preserve native accessibility arrival order relative to canonical Input.
    /// Embedded runtimes override only this routing boundary, not key/IME rules.
    fn perform_accessibility_action_after_input(
        &mut self,
        request: eui::SemanticsActionRequest,
        event_count: usize,
    ) {
        self.runtime_mut()
            .perform_semantics_action_after_input(request, event_count);
    }

    /// Aggregate registered renderer preferences before requesting the window device.
    fn gpu_requirements() -> render::core::device_profile::GpuRequirements {
        Default::default()
    }

    /// 适配器支持时才开启的应用 GPU 功能。
    fn optional_gpu_features() -> wgpu::Features {
        wgpu::Features::empty()
    }

    fn input_config() -> InputConfig {
        InputConfig::default()
    }

    /// Optional bundled RON source for applications whose bindings are owned by a file.
    /// The host validates and applies this source through `InputManager` before the first frame.
    fn input_config_source() -> Option<&'static str> {
        None
    }

    fn process_input(&mut self, _input: &InputFrame, _size: Vec2) {}

    #[cfg(target_arch = "wasm32")]
    fn web_file_drop_enabled() -> bool {
        false
    }

    #[cfg(target_arch = "wasm32")]
    fn web_can_drop_files(&self, _position: Vec2) -> bool {
        false
    }

    #[cfg(target_arch = "wasm32")]
    fn web_drop_files(&mut self, _files: web_sys::FileList, _position: Vec2) {}

    /// Prevents shutdown while the application still owns accepted background mutations.
    fn can_close_host_window(&mut self) -> bool {
        true
    }

    fn set_host_waker(&mut self, _wake: HostWaker) {}

    /// Native platform adapters can bind dialogs to their real Host window.
    /// The weak attachment grants no input/activation authority and owns no window.
    #[cfg(not(target_arch = "wasm32"))]
    fn attach_host_window(&mut self, _window: NativeHostWindow) {}

    /// Services queued application control work even while surface drawing is paused.
    /// Return true when projections changed and a normal input/layout pass is needed.
    fn service_host_work(&mut self) -> bool {
        false
    }

    /// A whole UI/font candidate failed. The Host suspends content input and
    /// publication, but continues accepted control work and GPU retirement.
    /// The default does not stop an editor Project or discard accepted writes.
    fn ui_preparation_failed(&mut self, _error: eui::FontLoadError) {}

    /// Optional one-shot, input-free replacement after application failure cleanup.
    /// A complete replacement must pass the same font and GPU preparation gates.
    /// Returning None keeps the failed content suspended without polling retries.
    fn ui_preparation_recovery_frame(&mut self, _size: Vec2) -> Option<FrameOutput> {
        None
    }

    /// The Host still observes actual OS focus while content dispatch is suspended.
    /// This is a platform fact, not a request to focus the window or a content action.
    fn suspended_ui_window_focus(&mut self, focused: bool) {
        self.runtime_mut()
            .scene_mut()
            .observe_suspended_window_focus(focused);
    }

    /// Unregister application-owned external images retired by control work.
    /// Runs on this window's Host even when drawing is hidden or unavailable.
    /// Only drain registrations here: do not create targets, wait for GPU or destroy textures.
    fn retire_external_images(
        &mut self,
        _images: &mut render::ui::external_image::ExternalImageRegistry,
    ) {
    }

    /// Consume only GPU completion receipts after the Host polls its device.
    /// Maps may finish later than the submission callback. This hook also runs
    /// while drawing is unavailable; it must not start sampling or author work.
    fn retire_gpu_receipts(&mut self) -> bool {
        false
    }

    /// Release queued surface-only GPU admission while drawing is unavailable.
    /// Submitted work and window-independent jobs continue to retire/advance normally.
    fn gpu_surface_unavailable(&mut self) {}

    /// Encodes application-owned GPU images after complete UI preparation and
    /// initial admission, before the UI pass. macOS and Web acquire after
    /// preparation. On transient acquisition failure, admitted offscreen work
    /// is still submitted for retirement. Other hosts acquire before encoding.
    fn encode_gpu_frame(&mut self, _frame: &mut UiGpuFrame<'_>) {}

    /// Append plans from independently laid out UI scenes that share this host's atlases.
    fn gpu_ui_surface_plans(&self, _plans: &mut Vec<eui::UiSurfacePlan>) {}

    /// Withdraw detached UI scenes' residency when a new renderer is installed.
    /// This affects paint only. Resizing a surface or changing DPI does not call it.
    fn invalidate_detached_ui_surface_residency(&mut self) {}

    /// Route detached scene residency. True requests another layout/paint turn.
    fn gpu_ui_surface_ready(
        &mut self,
        _image: eui::ExternalImageId,
        _generation: u64,
        _ready: bool,
    ) -> bool {
        false
    }

    /// Encode consumers of UI surfaces after their exact GPU outputs are available.
    fn encode_gpu_frame_after_ui_surfaces(&mut self, _frame: &mut UiSurfaceGpuFrame<'_>) {}

    /// Publish a successfully queued window image's matching interaction snapshot.
    fn gpu_frame_presented(&mut self) {}

    fn observe_ui_surface_stats(&mut self, _stats: render::ui::surface_cache::UiSurfaceStats) {}

    fn gpu_frame_resource_limits(&self) -> FrameResourceLimits {
        FrameResourceLimits::default()
    }

    /// Independent of logic/animation. A pending request alone does not drive repeated redraws;
    /// the host also requires progress or a GPU completion notification.
    fn gpu_frame_demand(&self) -> FrameDemand {
        FrameDemand::default()
    }

    /// Observes the most recently presented host frame.
    fn observe_host_frame(&mut self, _stats: HostFrameStats) {}

    /// Applications with continuous work outside EUI transitions can opt into
    /// paced redraws. Pure EUI applications remain event-driven while idle.
    fn needs_continuous_redraw(&self) -> bool {
        false
    }

    /// Selects the host's foreground redraw policy.
    ///
    /// Dirty mode remains animation-aware: EUI transitions and explicit
    /// continuous work temporarily drive frames and return to sleep when idle.
    fn frame_policy(&self) -> FramePolicy {
        FramePolicy::Dirty
    }

    /// Selects the UI renderer's diagnostic presentation mode.
    fn ui_debug_mode(&self) -> UiDebugMode {
        UiDebugMode::Normal
    }

    /// Controls whole-window retained UI layer compositing during continuous 3D redraws.
    fn ui_retained_layer_enabled(&self) -> bool {
        true
    }

    /// Classifies a logical window point for native title-bar behavior.
    ///
    /// Overlay-title-bar applications should return `DragRegion` only for
    /// non-interactive chrome. The host uses it for native dragging and
    /// double-click maximize without stealing clicks from application controls.
    fn window_chrome_hit_test(&self, _position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        WindowChromeHitTest::Client
    }

    /// Last arranged logical rectangles occupied by controls or blocking overlays
    /// over the native title bar. Native callbacks read this snapshot without
    /// borrowing the application or waiting for queued input delivery.
    fn window_chrome_interactive_regions(&self, _window_size: Vec2) -> Vec<math::Rect> {
        Vec::new()
    }

    /// Returns text that should replace the platform clipboard contents.
    ///
    /// Applications keep ownership of selection semantics; the desktop host
    /// owns the platform clipboard integration.
    fn take_clipboard_text(&mut self) -> Option<String> {
        None
    }

    /// Publishes the active retained editor's browser clipboard offer.
    /// Embedded scenes keep their own session and target identities.
    fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        let scene = self.runtime().scene();
        scene
            .clipboard_offer()
            .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot))
    }

    /// Routes acknowledgements to the scene that issued the request.
    fn complete_clipboard(&mut self, completion: eui::ClipboardCompletion) {
        self.runtime_mut()
            .scene_mut()
            .complete_clipboard(completion);
    }

    /// Describes application-owned commands that should appear in the native
    /// menu bar. The Web host ignores this platform capability.
    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        Vec::new()
    }

    /// Handles a command emitted by the native menu bar.
    fn handle_native_menu_command(&mut self, _command: &str) -> bool {
        false
    }

    /// Notifies the application when the host OS reports its initial or updated
    /// light/dark appearance. Return `true` when the UI theme changed and needs redraw.
    fn on_system_theme_changed(&mut self, _mode: eui::ThemeMode) -> bool {
        false
    }

    /// Notifies the application when the host OS reports its initial or updated
    /// "Reduce Motion" display accessibility preference (synced on startup and
    /// when a window regains OS focus). Return `true` when the UI theme changed
    /// and needs redraw.
    fn on_system_reduced_motion_changed(&mut self, _reduced_motion: bool) -> bool {
        false
    }

    /// Returns a one-shot screenshot capture request to fulfill on the next rendered frame.
    #[cfg(not(target_arch = "wasm32"))]
    fn take_screenshot_request(&mut self) -> Option<HostScreenshotRequest> {
        None
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        self.runtime_mut().update_with_input(size, input)
    }

    /// Optional automated performance scenario hook invoked when `EUI_PERF_AUTOPLAY=1`.
    /// Returns synthetic pointer/scroll events to feed through the real host input pipeline.
    #[cfg(not(target_arch = "wasm32"))]
    fn perf_autoplay_step(
        &mut self,
        _scenario: &str,
        _phase: crate::PerfPhase,
        _phase_frame: usize,
        _logical_size: Vec2,
    ) -> Vec<crate::PerfAutoplayEvent> {
        Vec::new()
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput;
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct HostWindowId(pub(crate) u64);

impl HostWindowId {
    pub const PRIMARY: Self = Self(0);

    pub const fn get(self) -> u64 {
        self.0
    }
}

pub struct AuxiliaryWindowRequest<U: EuiApplication> {
    pub spec: WindowSpec,
    app: U,
}

impl<U: EuiApplication> AuxiliaryWindowRequest<U> {
    pub fn new(spec: WindowSpec, app: U) -> Self {
        Self { spec, app }
    }

    pub(crate) fn into_parts(self) -> (WindowSpec, U) {
        (self.spec, self.app)
    }
}

/// Optional multi-window extension for desktop EUI applications.
///
/// Auxiliary windows use the same concrete application type so their entire
/// retained runtime can be returned to the primary application on close or
/// initialization failure.
pub trait MultiWindowEuiApplication: EuiApplication + Sized {
    fn take_auxiliary_window_requests(&mut self) -> Vec<AuxiliaryWindowRequest<Self>> {
        Vec::new()
    }

    fn auxiliary_window_closed(&mut self, _id: HostWindowId, _app: Self) {}

    fn auxiliary_window_open_failed(&mut self, _app: Self, _error: &anyhow::Error) {}

    /// Lets an auxiliary application close its current platform window.
    fn window_close_requested(&mut self) -> bool {
        false
    }
}

pub(crate) fn route_accessibility_actions(
    app: &mut impl EuiApplication,
    requests: Vec<eui::SemanticsActionRequest>,
    event_count: usize,
) {
    for request in requests {
        app.perform_accessibility_action_after_input(request, event_count);
    }
}
