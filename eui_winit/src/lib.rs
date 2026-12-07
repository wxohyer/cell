//! Desktop and Web host integration for EUI applications.
//!
//! This crate owns the winit event loop, normalized [`input::InputFrame`]
//! production, surface lifecycle, DPI conversion, IME placement, cursor state,
//! and UI atlas synchronization. Applications never receive raw window input.

mod accessibility;
mod clipboard;
mod input_trace;
#[cfg(target_os = "macos")]
mod macos_drawable_recovery;
#[cfg(target_os = "macos")]
mod macos_font_fault_title;
#[cfg(target_os = "macos")]
mod macos_scrub_cursor;
#[cfg(target_os = "macos")]
mod macos_titlebar_zoom;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_dialog;
mod platform;
#[cfg(not(target_arch = "wasm32"))]
mod startup_visibility;
mod surface_graph;
mod surface_settling;
mod ui_font_preparation;
mod ui_preparation_retry;

pub use platform::{
    AccessibilitySupport, AuxiliaryWindowSupport, MenuPresentation, PlatformCapabilities,
    PlatformKind, TitleBarPresentation,
};

use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::{collections::HashMap, time::Instant};

use eui::{CursorIcon, SharedUiMesh, UiFrame, UiRuntime};
use input::{InputConfig, InputFrame, InputManager, UiInputFrame};
use math::Vec2;
pub use render::core::frame_resources::{
    FrameDemand, FrameResourceBudget, FrameResourceLimits, FrameResourceStats, GpuReadbackSignal,
};
use render::core::upload_scheduler::UploadScheduler;
use render::{
    ActivityTransition, FrameScheduler, SurfaceErrorAction, UiMeshRenderer, UiRenderStats,
    core::bootstrap::{RenderBootstrap, initialize_with_optional_features, resize_surface},
    frame_time_seconds, surface_error_action,
};
pub use render::{FramePolicy, UiDebugMode, core::device_profile::GpuRequirements};
#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicBool, Ordering};
use wgpu::{Color, CurrentSurfaceTexture};
#[cfg(all(not(target_arch = "wasm32"), target_os = "macos"))]
use winit::platform::macos::{EventLoopBuilderExtMacOS, WindowAttributesExtMacOS};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::WindowEvent,
    window::{CursorIcon as WinitCursorIcon, Window, WindowAttributes},
};
#[cfg(not(target_arch = "wasm32"))]
use winit::{
    event::{ElementState, Event, MouseButton},
    event_loop::{ControlFlow, EventLoop},
};

#[cfg(any(target_arch = "wasm32", test))]
fn physical_size_for_css_size(size: LogicalSize<f64>, scale: f64) -> PhysicalSize<u32> {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    PhysicalSize::new(
        (size.width * scale).round().max(1.0) as u32,
        (size.height * scale).round().max(1.0) as u32,
    )
}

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
enum HostUserEvent {
    #[cfg(target_os = "macos")]
    NativeMenu(String),
    #[cfg(target_os = "macos")]
    Accessibility(winit::window::WindowId),
    ApplicationWork(winit::window::WindowId),
    #[cfg(target_arch = "wasm32")]
    WebDispose,
}

/// Background producers only wake the owning Host; application work runs at its safe point.
pub type HostWaker = Arc<dyn Fn() + Send + Sync + 'static>;

/// A non-owning attachment to the exact window that hosts this application.
#[cfg(not(target_arch = "wasm32"))]
pub type NativeHostWindow = std::sync::Weak<winit::window::Window>;

fn application_waker(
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
struct PendingApplicationWork {
    windows: std::collections::HashSet<winit::window::WindowId>,
    taken_this_turn: bool,
}
impl PendingApplicationWork {
    fn begin_turn(&mut self) {
        self.taken_this_turn = false;
    }
    /// Returns true only when this work needs a subsequent platform turn.
    fn notify(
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
    fn take(&mut self) -> Vec<winit::window::WindowId> {
        if std::mem::replace(&mut self.taken_this_turn, true) {
            return Vec::new();
        }
        self.windows.drain().collect()
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn preserve_queued_turn(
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
    fn forget(&mut self, owner: winit::window::WindowId) {
        self.windows.remove(&owner);
    }
}
fn deferred_application_work_flow() -> winit::event_loop::ControlFlow {
    // A platform yield, not a simulation delta or a duration-based fairness guess.
    winit::event_loop::ControlFlow::wait_duration(std::time::Duration::ZERO)
}

fn application_work_requires_frame<U: EuiApplication>(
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
    window_icon: Option<winit::window::Icon>,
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

    fn title_bar_style_for(&self, capabilities: PlatformCapabilities) -> WindowTitleBarStyle {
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
            mesh_changed,
        }
    }
}

fn drain_external_image_retirements(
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
    surfaces: &'a render::ui::surface_cache::UiSurfaceCache,
    surface_targets: &'a render::ui::target_pool::UiTargetPool,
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

fn accessibility_changed(hint: Option<bool>, mesh_changed: bool) -> bool {
    hint.unwrap_or(mesh_changed)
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
    /// initial admission, before the UI pass. Native first acquires a drawable;
    /// Web acquires after preparation. Encoding is not submission; a transient
    /// Web acquisition failure still submits admitted offscreen work for retirement.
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

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        self.runtime_mut().update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput;
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct HostWindowId(u64);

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

    fn into_parts(self) -> (WindowSpec, U) {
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

#[cfg(not(target_arch = "wasm32"))]
fn desktop_window_attributes(spec: &WindowSpec) -> WindowAttributes {
    let mut attributes = WindowAttributes::default()
        .with_title(&spec.title)
        .with_window_icon(spec.window_icon.clone())
        .with_inner_size(LogicalSize::new(spec.initial_size.0, spec.initial_size.1))
        .with_min_inner_size(LogicalSize::new(spec.min_size.0, spec.min_size.1));
    // AccessKit must attach to the NSView before its first visibility/focus.
    #[cfg(target_os = "macos")]
    {
        attributes = attributes.with_visible(false);
    }
    if let Some((x, y)) = spec.position {
        attributes = attributes.with_position(LogicalPosition::new(x, y));
    }
    #[cfg(target_os = "macos")]
    if spec.effective_title_bar_style() == WindowTitleBarStyle::Overlay {
        attributes = attributes
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true);
    }
    attributes
}

// A GPU surface may be temporarily occluded before Cocoa has delivered any
// visibility event (notably LaunchServices startup). Lost/Outdated recovery
// also needs a frame after reconfiguration, even when the extent is unchanged.
// Only real window events may set persistent occlusion. Reuse the existing
// bounded deadline; repeated failures must not reset it or request immediate RAFs.
fn retry_occluded_surface(scheduler: &mut FrameScheduler) {
    scheduler.set_frame_policy(FramePolicy::fixed(10));
    scheduler.set_continuous_redraw(true);
}

/// A resumed dirty host needs one redraw even when no animation is active.
/// Keep the scheduler's real occlusion/suspension state as the authority.
fn request_redraw_on_resume(transition: ActivityTransition, request_redraw: impl FnOnce()) -> bool {
    if transition != ActivityTransition::Resumed {
        return false;
    }
    request_redraw();
    log::debug!(target: "cell_host_trace", "activity resumed: requested one redraw");
    true
}

fn trace_window_event(window: &Window, event: &WindowEvent, scheduler: &FrameScheduler) {
    if !log::log_enabled!(target: "cell_host_trace", log::Level::Debug) {
        return;
    }
    let kind = match event {
        WindowEvent::Focused(value) => format!("Focused({value})"),
        WindowEvent::Occluded(value) => format!("Occluded({value})"),
        WindowEvent::RedrawRequested => "RedrawRequested".into(),
        WindowEvent::Resized(size) => format!("Resized({}x{})", size.width, size.height),
        WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
            format!("ScaleFactorChanged({scale_factor})")
        }
        WindowEvent::KeyboardInput { .. } => "KeyboardInput".into(),
        WindowEvent::ModifiersChanged(_) => "ModifiersChanged".into(),
        WindowEvent::MouseInput { .. } => "MouseInput".into(),
        WindowEvent::CursorMoved { .. } => "CursorMoved".into(),
        WindowEvent::CloseRequested => "CloseRequested".into(),
        _ => return,
    };
    log::debug!(target: "cell_host_trace", "window={:?} event={} scheduler={:?}", window.id(), kind, scheduler);
}

/// Shared desktop recipe: do not request ignoring other active applications.
#[cfg(not(target_arch = "wasm32"))]
fn desktop_event_loop_builder() -> winit::event_loop::EventLoopBuilder<HostUserEvent> {
    #[allow(unused_mut)]
    let mut builder = EventLoop::<HostUserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    builder.with_activate_ignoring_other_apps(false);
    builder
}

/// Launch an EUI application in the shared native winit/wgpu host.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_app<U: EuiApplication>(spec: WindowSpec) -> anyhow::Result<()> {
    let _ = env_logger::Builder::from_env(env_logger::Env::default())
        .format_timestamp_millis()
        .try_init();
    let event_loop = desktop_event_loop_builder().build()?;
    install_native_menu_event_handler(&event_loop);
    let accessibility_proxy = event_loop.create_proxy();
    let attributes = desktop_window_attributes(&spec);
    #[allow(deprecated)]
    let window = Arc::new(event_loop.create_window(attributes)?);
    window.set_ime_allowed(true);

    let mut state = pollster::block_on(HostState::<U>::new(
        Arc::clone(&window),
        spec.clear_color,
        spec.effective_title_bar_style(),
    ))?;
    #[cfg(target_os = "macos")]
    {
        state.scrub_cursor = Some(event_loop.create_custom_cursor(macos_scrub_cursor::source()));
    }
    state
        .app
        .set_host_waker(application_waker(accessibility_proxy.clone(), window.id()));
    #[cfg(target_os = "macos")]
    state
        .accessibility
        .set_event_loop_proxy(accessibility_proxy.clone());
    #[cfg(target_os = "macos")]
    let app_name = spec.effective_app_name().to_owned();
    #[cfg(target_os = "macos")]
    let mut native_menu_groups = state.app.native_menu_groups();
    #[cfg(target_os = "macos")]
    let mut native_menu = None;
    #[cfg(target_os = "macos")]
    let mut native_menu_retired = false;
    let mut scheduler = FrameScheduler::default();
    let mut application_work = PendingApplicationWork::default();
    // Keep the scheduler active until the first RedrawRequested is delivered.
    // Some platforms may discard a redraw requested before `run` starts, so
    // entering event-driven mode here can leave a newly opened window blank.
    window.request_redraw();

    #[allow(deprecated)]
    event_loop.run(move |event, target| match event {
        Event::NewEvents(_) => application_work.begin_turn(),
        Event::WindowEvent { event, window_id } if window_id == window.id() => {
            #[cfg(target_os = "macos")]
            if matches!(&event, WindowEvent::Destroyed) {
                retire_native_menu(
                    &mut native_menu,
                    &mut native_menu_retired,
                    NativeMenuExitEvent::WindowDestroyed { primary: true },
                );
            }
            let activity = scheduler.handle_window_event(&event);
            if activity == ActivityTransition::Paused { state.app.gpu_surface_unavailable(); }
            if request_redraw_on_resume(activity, || {
                window.request_redraw()
            }) {
                state.reset_frame_clock();
            }
            trace_window_event(&window, &event, &scheduler);
            state.collect_input(&event);
            state.request_native_input_redraw(&event);
            match event {
                WindowEvent::CloseRequested => {
                    if state.app.can_close_host_window() { target.exit(); }
                    else { state.advance_frame(); window.request_redraw(); }
                },
                WindowEvent::Resized(size) => state.resize(size),
                WindowEvent::ScaleFactorChanged { .. } => state.resize(window.inner_size()),
                WindowEvent::RedrawRequested => {
                    if scheduler.is_active() {
                        state.begin_native_redraw();
                        state.advance_frame();
                    }
                    if scheduler.is_active() {
                        match state.render() {
                            Ok(_) => {
                                scheduler.set_frame_policy(state.app.frame_policy());
                                scheduler.set_continuous_redraw(state.animations_active);
                            }
                            Err(HostRenderError::Font) => {
                                scheduler.set_frame_policy(FramePolicy::Dirty);
                                scheduler.set_continuous_redraw(false);
                            }
                            Err(HostRenderError::SurfaceRepaint) => {}
                            Err(HostRenderError::Resources(error)) => {
                                state.log_native_gpu_submission_error(error);
                            }
                            Err(HostRenderError::Surface(error)) => match surface_error_action(&error) {
                                SurfaceErrorAction::Reconfigure => {
                                    state.reconfigure_surface();
                                    retry_occluded_surface(&mut scheduler);
                                },
                                SurfaceErrorAction::SkipFrame => {}
                                SurfaceErrorAction::PauseUntilVisible => {
                                    retry_occluded_surface(&mut scheduler)
                                }
                                SurfaceErrorAction::Report => {
                                    log::error!("render error: {error:?}");
                                }
                            },
                        }
                    }
                }
                _ => {}
            }
        }
        Event::Suspended => {
            state.app.gpu_surface_unavailable();
            scheduler.set_suspended(true);
        }
        Event::Resumed => {
            if let Some(focused) = state.publish_startup_visibility() {
                scheduler.handle_window_event(&WindowEvent::Focused(focused));
            }
            #[cfg(target_os = "macos")]
            with_live_native_menu(native_menu_retired, || {
                if native_menu.is_none() && !native_menu_groups.is_empty() {
                    match install_macos_menu(&app_name, &native_menu_groups) {
                        Ok(menu) => native_menu = Some(menu),
                        Err(error) => log::error!("failed to install macOS application menu: {error}"),
                    }
                }
            });
            if request_redraw_on_resume(scheduler.set_suspended(false), || window.request_redraw())
            {
                state.reset_frame_clock();
            }
        }
        #[cfg(target_os = "macos")]
        Event::UserEvent(HostUserEvent::NativeMenu(command)) => {
            log::debug!(target: "cell_host_trace", "window={:?} native_menu command={} mono_ms={:.3}", window.id(), command, frame_time_seconds() * 1000.0);
            if command == "cell.host.quit" {
                if state.app.can_close_host_window() { target.exit(); }
                else { state.advance_frame(); window.request_redraw(); }
            } else if state.app.handle_native_menu_command(&command) {
                window.request_redraw();
            }
        }
        #[cfg(target_os = "macos")]
        Event::UserEvent(HostUserEvent::Accessibility(window_id)) => {
            if window_id == window.id() {
                log::debug!(target: "cell_host_trace", "window={:?} AX user event scheduler={:?}", window.id(), scheduler);
                // AX requests must commit even when the OS suppresses redraws.
                state.advance_frame();
                window.request_redraw();
            }
        }
        Event::UserEvent(HostUserEvent::ApplicationWork(window_id)) => {
            if application_work.notify(window.id(), window_id) {
                target.set_control_flow(deferred_application_work_flow());
            }
        }
        Event::AboutToWait => {
            let ready = application_work.take();
            for notified in ready {
                if application_work_requires_frame(&mut state.app, window.id(), notified) {
                    state.advance_frame();
                    window.request_redraw();
                }
            }
            #[cfg(target_os = "macos")]
            with_live_native_menu(native_menu_retired, || {
                let latest = state.app.native_menu_groups();
                if latest != native_menu_groups {
                    native_menu_groups = latest;
                    native_menu = if native_menu_groups.is_empty() {
                        None
                    } else {
                        match install_macos_menu(&app_name, &native_menu_groups) {
                            Ok(menu) => Some(menu),
                            Err(error) => {
                                log::error!("failed to refresh macOS application menu: {error}");
                                None
                            }
                        }
                    };
                }
            });
            let frame_flow = state.poll_and_schedule_native_frame(&mut scheduler);
            let redraw = state.service_native_cursor_redraw(scheduler.is_active());
            target.set_control_flow(application_work.preserve_queued_turn(merge_control_flow(redraw, frame_flow)));
        }
        #[cfg(target_os = "macos")]
        Event::LoopExiting => retire_native_menu(
            &mut native_menu,
            &mut native_menu_retired,
            NativeMenuExitEvent::LoopExiting,
        ),
        _ => {}
    })?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
struct DesktopWindowHost<U: MultiWindowEuiApplication> {
    host_id: HostWindowId,
    state: HostState<'static, U>,
    scheduler: FrameScheduler,
}

/// Launches a desktop EUI application with independently rendered auxiliary windows.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_multi_window_app<U: MultiWindowEuiApplication>(spec: WindowSpec) -> anyhow::Result<()> {
    let _ = env_logger::Builder::from_env(env_logger::Env::default())
        .format_timestamp_millis()
        .try_init();
    let event_loop = desktop_event_loop_builder().build()?;
    install_native_menu_event_handler(&event_loop);
    let accessibility_proxy = event_loop.create_proxy();
    #[allow(deprecated)]
    let window = Arc::new(event_loop.create_window(desktop_window_attributes(&spec))?);
    window.set_ime_allowed(true);
    let primary_window = window.id();
    let mut state: HostState<'static, U> = pollster::block_on(HostState::new(
        Arc::clone(&window),
        spec.clear_color,
        spec.effective_title_bar_style(),
    ))?;
    #[cfg(target_os = "macos")]
    {
        state.scrub_cursor = Some(event_loop.create_custom_cursor(macos_scrub_cursor::source()));
    }
    state
        .app
        .set_host_waker(application_waker(accessibility_proxy.clone(), window.id()));
    #[cfg(target_os = "macos")]
    state
        .accessibility
        .set_event_loop_proxy(accessibility_proxy.clone());
    let mut windows = HashMap::from([(
        primary_window,
        DesktopWindowHost {
            host_id: HostWindowId::PRIMARY,
            state,
            scheduler: FrameScheduler::default(),
        },
    )]);
    #[cfg(target_os = "macos")]
    let app_name = spec.effective_app_name().to_owned();
    #[cfg(target_os = "macos")]
    let mut native_menu_groups = windows
        .get(&primary_window)
        .expect("primary window was just inserted")
        .state
        .app
        .native_menu_groups();
    #[cfg(target_os = "macos")]
    let mut native_menu = None;
    #[cfg(target_os = "macos")]
    let mut native_menu_retired = false;
    let mut next_host_id = 1_u64;
    window.request_redraw();

    let mut application_work = PendingApplicationWork::default();
    #[allow(deprecated)]
    event_loop.run(move |event, target| match event {
        Event::NewEvents(_) => application_work.begin_turn(),
        Event::WindowEvent { event, window_id } => {
            #[cfg(target_os = "macos")]
            if matches!(&event, WindowEvent::Destroyed) {
                retire_native_menu(
                    &mut native_menu,
                    &mut native_menu_retired,
                    NativeMenuExitEvent::WindowDestroyed {
                        primary: window_id == primary_window,
                    },
                );
            }
            if matches!(event, WindowEvent::CloseRequested) {
                if window_id == primary_window {
                    let allowed = windows.values_mut().all(|host| host.state.app.can_close_host_window());
                    if allowed { target.exit(); }
                    else { for host in windows.values_mut() { host.state.advance_frame(); host.state.window.request_redraw(); } }
                    return;
                }
                if windows.get_mut(&window_id).is_some_and(|host| !host.state.app.can_close_host_window()) {
                    if let Some(host) = windows.get_mut(&window_id) { host.state.advance_frame(); host.state.window.request_redraw(); }
                    return;
                }
                application_work.forget(window_id);
                if let Some(closed) = windows.remove(&window_id) {
                    let host_id = closed.host_id;
                    let app = closed.state.into_app();
                    if let Some(primary) = windows.get_mut(&primary_window) {
                        primary.state.app.auxiliary_window_closed(host_id, app);
                        primary.state.window.request_redraw();
                    }
                }
                return;
            }

            let mut requests = Vec::new();
            let mut close_auxiliary = false;
            if let Some(host) = windows.get_mut(&window_id) {
                let activity = host.scheduler.handle_window_event(&event);
                if activity == ActivityTransition::Paused { host.state.app.gpu_surface_unavailable(); }
                if request_redraw_on_resume(activity, || {
                    host.state.window.request_redraw()
                }) {
                    host.state.reset_frame_clock();
                }
                trace_window_event(&host.state.window, &event, &host.scheduler);
                host.state.collect_input(&event);
                host.state.request_native_input_redraw(&event);
                match event {
                    WindowEvent::Resized(size) => host.state.resize(size),
                    WindowEvent::ScaleFactorChanged { .. } => {
                        host.state.resize(host.state.window.inner_size());
                    }
                    WindowEvent::RedrawRequested => {
                        if host.scheduler.is_active() {
                            host.state.begin_native_redraw();
                            host.state.advance_frame();
                        }
                        if host.scheduler.is_active() {
                            match host.state.render() {
                                Ok(_) => {
                                    host.scheduler
                                        .set_frame_policy(host.state.app.frame_policy());
                                    host.scheduler
                                        .set_continuous_redraw(host.state.animations_active);
                                }
                                Err(HostRenderError::Font) => {
                                    host.scheduler.set_frame_policy(FramePolicy::Dirty);
                                    host.scheduler.set_continuous_redraw(false);
                                }
                                Err(HostRenderError::SurfaceRepaint) => {}
                                Err(HostRenderError::Resources(error)) => {
                                    host.state.log_native_gpu_submission_error(error);
                                }
                                Err(HostRenderError::Surface(error)) => match surface_error_action(&error) {
                                    SurfaceErrorAction::Reconfigure => {
                                        host.state.reconfigure_surface();
                                        retry_occluded_surface(&mut host.scheduler);
                                    }
                                    SurfaceErrorAction::SkipFrame => {}
                                    SurfaceErrorAction::PauseUntilVisible => {
                                        retry_occluded_surface(&mut host.scheduler)
                                    }
                                    SurfaceErrorAction::Report => {
                                        log::error!("render error: {error:?}");
                                    }
                                },
                            }
                            requests = host.state.app.take_auxiliary_window_requests();
                            close_auxiliary = window_id != primary_window
                                && host.state.app.window_close_requested();
                        }
                    }
                    _ => {}
                }
            }

            if close_auxiliary {
                application_work.forget(window_id);
                if let Some(closed) = windows.remove(&window_id) {
                    let host_id = closed.host_id;
                    let app = closed.state.into_app();
                    if let Some(primary) = windows.get_mut(&primary_window) {
                        primary.state.app.auxiliary_window_closed(host_id, app);
                        primary.state.window.request_redraw();
                    }
                }
                return;
            }

            for request in requests {
                let host_id = HostWindowId(next_host_id);
                next_host_id += 1;
                let (spec, app) = request.into_parts();
                let window = match target.create_window(desktop_window_attributes(&spec)) {
                    Ok(window) => Arc::new(window),
                    Err(error) => {
                        if let Some(primary) = windows.get_mut(&primary_window) {
                            primary
                                .state
                                .app
                                .auxiliary_window_open_failed(app, &anyhow::Error::new(error));
                            primary.state.window.request_redraw();
                        }
                        continue;
                    }
                };
                window.set_ime_allowed(true);
                let window_id = window.id();
                match pollster::block_on(HostState::new_with_app(
                    Arc::clone(&window),
                    spec.clear_color,
                    spec.effective_title_bar_style(),
                    app,
                )) {
                    Ok(mut state) => {
                        #[cfg(target_os = "macos")]
                        {
                            state.scrub_cursor = windows
                                .get(&primary_window)
                                .and_then(|primary| primary.state.scrub_cursor.clone());
                        }
                        state.app.set_host_waker(application_waker(accessibility_proxy.clone(), window_id));
                        #[cfg(target_os = "macos")]
                        state
                            .accessibility
                            .set_event_loop_proxy(accessibility_proxy.clone());
                        let mut scheduler = FrameScheduler::default();
                        if let Some(focused) = state.publish_startup_visibility() {
                            scheduler.handle_window_event(&WindowEvent::Focused(focused));
                        }
                        window.request_redraw();
                        windows.insert(
                            window_id,
                            DesktopWindowHost {
                                host_id,
                                state,
                                scheduler,
                            },
                        );
                    }
                    Err((error, app)) => {
                        if let Some(primary) = windows.get_mut(&primary_window) {
                            primary.state.app.auxiliary_window_open_failed(app, &error);
                            primary.state.window.request_redraw();
                        }
                    }
                }
            }
        }
        Event::Suspended => {
            for host in windows.values_mut() {
                host.state.app.gpu_surface_unavailable();
                host.scheduler.set_suspended(true);
            }
        }
        Event::Resumed => {
            #[cfg(target_os = "macos")]
            with_live_native_menu(native_menu_retired, || {
                if native_menu.is_none() && !native_menu_groups.is_empty() {
                    match install_macos_menu(&app_name, &native_menu_groups) {
                        Ok(menu) => native_menu = Some(menu),
                        Err(error) => log::error!("failed to install macOS application menu: {error}"),
                    }
                }
            });
            for host in windows.values_mut() {
                if let Some(focused) = host.state.publish_startup_visibility() {
                    host.scheduler.handle_window_event(&WindowEvent::Focused(focused));
                }
                if request_redraw_on_resume(host.scheduler.set_suspended(false), || {
                    host.state.window.request_redraw()
                }) {
                    host.state.reset_frame_clock();
                }
            }
        }
        #[cfg(target_os = "macos")]
        Event::UserEvent(HostUserEvent::NativeMenu(command)) => {
            log::debug!(target: "cell_host_trace", "native_menu primary={:?} command={} mono_ms={:.3}", primary_window, command, frame_time_seconds() * 1000.0);
            if command == "cell.host.quit" {
                let allowed = windows.values_mut().all(|host| host.state.app.can_close_host_window());
                if allowed { target.exit(); }
                else { for host in windows.values_mut() { host.state.advance_frame(); host.state.window.request_redraw(); } }
                return;
            }
            if let Some(primary) = windows.get_mut(&primary_window)
                && primary.state.app.handle_native_menu_command(&command)
            {
                primary.state.window.request_redraw();
            }
        }
        #[cfg(target_os = "macos")]
        Event::UserEvent(HostUserEvent::Accessibility(window_id)) => {
            if let Some(host) = windows.get_mut(&window_id) {
                log::debug!(target: "cell_host_trace", "window={:?} AX user event scheduler={:?}", window_id, host.scheduler);
                host.state.advance_frame();
                host.state.window.request_redraw();
            }
        }
        Event::UserEvent(HostUserEvent::ApplicationWork(window_id)) => {
            if windows.contains_key(&window_id)
                && application_work.notify(window_id, window_id) {
                target.set_control_flow(deferred_application_work_flow());
            }
        }
        Event::AboutToWait => {
            // Snapshot every window before servicing any App. A callback may
            // wake itself or another window, but both wait for the next turn.
            let ready = application_work.take();
            for notified in ready {
                if let Some(host) = windows.get_mut(&notified)
                    && application_work_requires_frame(&mut host.state.app, host.state.window.id(), notified) {
                    host.state.advance_frame();
                    host.state.window.request_redraw();
                }
            }
            #[cfg(target_os = "macos")]
            with_live_native_menu(native_menu_retired, || {
                if let Some(primary) = windows.get(&primary_window) {
                    let latest = primary.state.app.native_menu_groups();
                    if latest != native_menu_groups {
                        native_menu_groups = latest;
                        native_menu = if native_menu_groups.is_empty() {
                            None
                        } else {
                            match install_macos_menu(&app_name, &native_menu_groups) {
                                Ok(menu) => Some(menu),
                                Err(error) => {
                                    log::error!("failed to refresh macOS application menu: {error}");
                                    None
                                }
                            }
                        };
                    }
                }
            });
            let mut control_flow = ControlFlow::Wait;
            for host in windows.values_mut() {
                control_flow = merge_control_flow(
                    control_flow,
                    host.state.poll_and_schedule_native_frame(&mut host.scheduler),
                );
                control_flow = merge_control_flow(control_flow, host.state.service_native_cursor_redraw(host.scheduler.is_active()));
            }
            target.set_control_flow(application_work.preserve_queued_turn(control_flow));
        }
        #[cfg(target_os = "macos")]
        Event::LoopExiting => retire_native_menu(
            &mut native_menu,
            &mut native_menu_retired,
            NativeMenuExitEvent::LoopExiting,
        ),
        _ => {}
    })?;
    Ok(())
}

/// Only the application's primary window or the whole loop retires its menu.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug)]
enum NativeMenuExitEvent {
    WindowDestroyed { primary: bool },
    LoopExiting,
}

/// Drop the existing owner before returning to AppKit's nested menu loop. Muda's
/// native menu references already cancel tracking in Drop; no native pointer is kept.
#[cfg(any(target_os = "macos", test))]
fn retire_native_menu<T>(menu: &mut Option<T>, retired: &mut bool, event: NativeMenuExitEvent) {
    log::debug!(target: "cell_host_trace",
        "native_menu_exit event={event:?} phase=received retired={} has_menu={}",
        *retired, menu.is_some());
    if matches!(
        event,
        NativeMenuExitEvent::WindowDestroyed { primary: false }
    ) {
        return;
    }
    // Close installation before Drop, including any native callbacks it queues.
    *retired = true;
    log::debug!(target: "cell_host_trace",
        "native_menu_exit event={event:?} phase=before_take has_menu={}", menu.is_some());
    let taken = menu.take();
    let had_menu = taken.is_some();
    log::debug!(target: "cell_host_trace",
        "native_menu_exit event={event:?} phase=owner_taken had_menu={had_menu}");
    drop(taken);
    log::debug!(target: "cell_host_trace",
        "native_menu_exit event={event:?} phase=owner_dropped had_menu={had_menu}");
}

/// Both Resumed installation and AboutToWait refresh obey the same irreversible gate.
#[cfg(any(target_os = "macos", test))]
fn with_live_native_menu(retired: bool, update: impl FnOnce()) {
    if !retired {
        update();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn install_native_menu_event_handler(event_loop: &EventLoop<HostUserEvent>) {
    #[cfg(target_os = "macos")]
    {
        let proxy = event_loop.create_proxy();
        muda::MenuEvent::set_event_handler(Some(move |event: muda::MenuEvent| {
            let _ = proxy.send_event(HostUserEvent::NativeMenu(event.id.0));
        }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = event_loop;
}

#[cfg(target_os = "macos")]
fn install_macos_menu(
    app_name: &str,
    groups: &[NativeMenuGroup],
) -> anyhow::Result<muda::Menu> {
    use muda::{Menu, MenuItem, PredefinedMenuItem, Submenu};

    let menu = Menu::new();
    let application = Submenu::new(app_name, true);
    application.append(&PredefinedMenuItem::about(None, None))?;
    application.append(&PredefinedMenuItem::separator())?;
    application.append(&PredefinedMenuItem::services(None))?;
    application.append(&PredefinedMenuItem::separator())?;
    application.append(&PredefinedMenuItem::hide(None))?;
    application.append(&PredefinedMenuItem::hide_others(None))?;
    application.append(&PredefinedMenuItem::show_all(None))?;
    application.append(&PredefinedMenuItem::separator())?;
    application.append(&MenuItem::with_id(
        "cell.host.quit",
        "退出",
        true,
        Some("CmdOrCtrl+Q".parse()?),
    ))?;
    menu.append(&application)?;

    for group in groups {
        let submenu = Submenu::new(&group.title, true);
        append_native_items(&submenu, &group.items)?;
        menu.append(&submenu)?;
    }
    fn append_native_items(parent: &Submenu, items: &[NativeMenuItem]) -> anyhow::Result<()> {
        for item in items {
            if let Some(children) = &item.children {
                let submenu = Submenu::new(&item.title, item.enabled);
                append_native_items(&submenu, children)?;
                parent.append(&submenu)?;
            } else {
                let accelerator = item.accelerator.as_deref().map(str::parse).transpose()?;
                parent.append(&MenuItem::with_id(
                    &item.command,
                    &item.title,
                    item.enabled,
                    accelerator,
                ))?;
            }
        }
        Ok(())
    }
    menu.init_for_nsapp();
    Ok(menu)
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_control_flow(left: ControlFlow, right: ControlFlow) -> ControlFlow {
    match (left, right) {
        (ControlFlow::Poll, _) | (_, ControlFlow::Poll) => ControlFlow::Poll,
        (ControlFlow::Wait, value) | (value, ControlFlow::Wait) => value,
        (ControlFlow::WaitUntil(left), ControlFlow::WaitUntil(right)) => {
            ControlFlow::WaitUntil(Instant::min(left, right))
        }
    }
}

/// GPU retirement may need another device poll even when the UI is completely idle or hidden.
/// This changes only the event-loop wakeup deadline, never the scheduler's redraw demand.
#[cfg(not(target_arch = "wasm32"))]
fn completion_control_flow(flow: ControlFlow, pending: bool, now: Instant) -> ControlFlow {
    if pending {
        merge_control_flow(
            flow,
            ControlFlow::WaitUntil(now + std::time::Duration::from_millis(16)),
        )
    } else {
        flow
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_frame_control_flow(
    scheduler: &FrameScheduler,
    submission_deferred: bool,
    pending: bool,
    now: Instant,
) -> ControlFlow {
    let drawing = if submission_deferred {
        ControlFlow::Wait
    } else {
        scheduler.control_flow()
    };
    completion_control_flow(drawing, pending, now)
}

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
enum WebGpuStartup {
    #[default]
    AwaitingFrame,
    Validating,
    Ready,
    Failed,
}

#[cfg(any(target_arch = "wasm32", test))]
impl WebGpuStartup {
    fn begin_frame(&mut self) -> bool {
        if *self != Self::AwaitingFrame {
            return false;
        }
        *self = Self::Validating;
        true
    }

    fn complete_frame(&mut self, valid: bool) -> bool {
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
fn browser_pinch_delta(delta_y: f64, delta_mode: u32) -> Option<f32> {
    let pixels = match delta_mode {
        0 => delta_y,
        1 => delta_y * 16.,
        2 => delta_y * 300.,
        _ => return None,
    };
    (pixels.is_finite() && pixels.abs() > f64::EPSILON)
        .then(|| (-pixels * 0.01).clamp(-0.5, 0.5) as f32)
}

#[cfg(test)]
mod web_pinch_tests {
    use super::browser_pinch_delta;

    #[test]
    fn ctrl_wheel_delta_preserves_pinch_direction_and_bounds() {
        assert!((browser_pinch_delta(-10., 0).unwrap() - 0.1).abs() < 1e-6);
        assert!((browser_pinch_delta(10., 0).unwrap() + 0.1).abs() < 1e-6);
        assert_eq!(browser_pinch_delta(-1000., 0), Some(0.5));
        assert_eq!(browser_pinch_delta(f64::NAN, 0), None);
        assert_eq!(browser_pinch_delta(1., 9), None);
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
        window::WindowId,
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
            }
            if self.try_exit(event_loop) {
                return;
            }
            // Browser event loops do not reliably wake a suspended wasm task
            // for `WaitUntil` deadlines. Polling here is implemented by winit
            // through the browser animation-frame loop; the scheduler above
            // still gates actual redraw requests to the selected fixed rate.
            // A truly idle dirty-only policy keeps using `Wait`.
            let control_flow = match self.scheduler.control_flow() {
                ControlFlow::Wait => ControlFlow::Wait,
                ControlFlow::Poll | ControlFlow::WaitUntil(_) => ControlFlow::Poll,
            };
            event_loop.set_control_flow(control_flow);
        }

        fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
            self.disposed.set(true);
            self.pinch = None;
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

    pub(super) fn set_startup_status(message: &str) {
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

    pub(super) fn clear_startup_status() {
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

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OverlayTitleBarAction {
    BeginDrag,
    ToggleMaximize,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct OverlayTitleBarInteraction {
    enabled: bool,
    cursor_position: Option<Vec2>,
    last_click: Option<(Instant, Vec2)>,
    consume_left_release: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl OverlayTitleBarInteraction {
    const DOUBLE_CLICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);
    const DOUBLE_CLICK_DISTANCE: f32 = 5.0;

    fn new(style: WindowTitleBarStyle) -> Self {
        Self {
            enabled: style == WindowTitleBarStyle::Overlay,
            cursor_position: None,
            last_click: None,
            consume_left_release: false,
        }
    }

    fn register_click(
        &mut self,
        position: Vec2,
        now: Instant,
        drag_region: bool,
    ) -> Option<OverlayTitleBarAction> {
        if !self.enabled || !drag_region {
            self.last_click = None;
            self.consume_left_release = false;
            return None;
        }
        self.consume_left_release = true;
        let is_double_click = self
            .last_click
            .is_some_and(|(previous_time, previous_position)| {
                now.saturating_duration_since(previous_time) <= Self::DOUBLE_CLICK_INTERVAL
                    && (position - previous_position).length_squared()
                        <= Self::DOUBLE_CLICK_DISTANCE * Self::DOUBLE_CLICK_DISTANCE
            });
        if is_double_click {
            self.last_click = None;
            Some(OverlayTitleBarAction::ToggleMaximize)
        } else {
            self.last_click = Some((now, position));
            Some(OverlayTitleBarAction::BeginDrag)
        }
    }
}

#[derive(Debug)]
enum HostRenderError {
    Surface(CurrentSurfaceTexture),
    SurfaceRepaint,
    Font,
    Resources(render::core::resource_budget::ResourceBudgetError),
}

/// Drops before the host's render resources, including when an auxiliary host returns its app.
/// Ordinary window closure is not device loss: a timeout must keep the conservative frame pins.
#[cfg(not(target_arch = "wasm32"))]
struct GpuCompletionGuard(Arc<render::DeviceResources>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for GpuCompletionGuard {
    fn drop(&mut self) {
        if !self.0.has_pending_frames() {
            return;
        }
        if let Err(error) = self.0.device().poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        }) {
            log::error!(
                "GPU completion drain on host close failed: {error}; submitted pins remain retained"
            );
        } else if self.0.has_pending_frames() {
            log::warn!(
                "GPU submissions remain after host completion drain; submitted pins remain retained"
            );
        }
    }
}

/// Desired screen-uniform update retained independently from CPU UI mesh
/// preparation. A successful mesh upload cannot erase a failed viewport update.
#[derive(Default)]
struct HostViewportPreparation {
    target: Option<Vec2>,
    retry: ui_preparation_retry::UiPreparationRetry,
}

impl HostViewportPreparation {
    fn request(&mut self, target: Vec2) {
        self.target = Some(target);
        self.retry.prepared();
    }

    fn prepare(
        &mut self,
        context: &render::core::context::RenderContext<'_>,
        renderer: &mut UiMeshRenderer,
    ) -> Result<(), render::core::resource_budget::ResourceBudgetError> {
        let Some(target) = self.target else {
            return Ok(());
        };
        let had_pending_frames = context.device_resources().has_pending_frames();
        if renderer.update_viewport_translated(context, target, Vec2::ZERO) {
            self.target = None;
            self.retry.prepared();
            return Ok(());
        }
        let error = renderer.resource_error().unwrap_or(
            render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                "invalid host logical viewport",
            ),
        );
        self.retry.rejected(error, had_pending_frames);
        Err(error)
    }

    fn take_ready(
        &mut self,
        drawing_allowed: bool,
        budget_valid: bool,
        frames_pending: bool,
    ) -> bool {
        self.retry
            .take_ready(drawing_allowed, budget_valid, frames_pending)
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    fn pending(&self) -> bool {
        self.retry.pending()
    }
}

fn surface_resize_requires_configuration(
    current: PhysicalSize<u32>,
    target: PhysicalSize<u32>,
    force: bool,
) -> bool {
    target.width != 0 && target.height != 0 && (force || current != target)
}

/// Web canvas configuration is destructive, so retain the latest requested
/// extent until the complete new UI, viewport and frame admission are ready.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
struct DeferredSurfaceConfiguration {
    target: Option<PhysicalSize<u32>>,
    force: bool,
    frame_pending: bool,
}
#[cfg(any(target_arch = "wasm32", test))]
impl DeferredSurfaceConfiguration {
    fn request(&mut self, current: PhysicalSize<u32>, target: PhysicalSize<u32>, force: bool) {
        if target.width == 0 || target.height == 0 {
            self.target = None;
            self.force = false;
            self.frame_pending = false;
            return;
        }
        self.frame_pending = true;
        let force = force || self.force;
        self.target =
            surface_resize_requires_configuration(current, target, force).then_some(target);
        self.force = self.target.is_some() && force;
    }
    fn pending(&self) -> bool {
        self.target.is_some()
    }
    #[cfg(test)]
    fn needs_complete_frame(&self) -> bool {
        self.frame_pending
    }
    fn take_ready(
        &mut self,
        mesh_ready: bool,
        viewport_ready: bool,
        admitted: bool,
    ) -> Option<PhysicalSize<u32>> {
        if !mesh_ready || !viewport_ready || !admitted {
            return None;
        }
        self.force = false;
        self.frame_pending = false;
        self.target.take()
    }
}

fn host_viewport_target(logical_size: Vec2) -> Vec2 {
    // Preserve the prior update_viewport width/height rounding and minimum1.
    Vec2::new(
        (logical_size.x.round() as u32).max(1) as f32,
        (logical_size.y.round() as u32).max(1) as f32,
    )
}

struct HostState<'a, U: EuiApplication> {
    input_trace: input_trace::InputTrace,
    mesh_provenance: input_trace::MeshProvenance,
    #[cfg(not(target_arch = "wasm32"))]
    startup_visibility: startup_visibility::StartupVisibility,
    #[cfg(not(target_arch = "wasm32"))]
    _gpu_completion: GpuCompletionGuard,
    window: Arc<Window>,
    bootstrap: RenderBootstrap<'a>,
    renderer: UiMeshRenderer,
    retained_layer_override: Option<bool>,
    surface_cache: render::ui::surface_cache::UiSurfaceCache,
    surface_settling: surface_settling::SurfaceSettling,
    app: U,
    physical_size: PhysicalSize<u32>,
    logical_size: Vec2,
    cursor_icon: Option<CursorIcon>,
    #[cfg(target_os = "macos")]
    scrub_cursor: Option<winit::window::CustomCursor>,
    input: InputManager,
    clear_color: Color,
    #[cfg(target_os = "macos")]
    drawable_recovery: macos_drawable_recovery::DrawableRecovery,
    last_frame_seconds: f64,
    current_frame_interval_ms: f64,
    has_uploaded_mesh: bool,
    animations_active: bool,
    gpu_submission_deferred: bool,
    ui_preparation_retry: ui_preparation_retry::UiPreparationRetry,
    ui_font_preparation: ui_font_preparation::UiFontPreparation,
    ui_font_previous_title: Option<String>,
    #[cfg(target_os = "macos")]
    ui_font_native_title: macos_font_fault_title::FontFaultTitle,
    viewport_preparation: HostViewportPreparation,
    #[cfg(target_arch = "wasm32")]
    deferred_surface_configuration: DeferredSurfaceConfiguration,
    uploads: Arc<UploadScheduler>,
    resource_ready_pending: bool,
    resource_upload_waiting_for_slot: bool,
    upload_completion_generation: u64,
    readback_generation: Option<u64>,
    readback_was_pending: bool,
    submitted_readbacks: Vec<std::sync::Weak<GpuReadbackSignal>>,
    #[cfg(target_arch = "wasm32")]
    resource_completion_wake_armed: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    overlay_title_bar: OverlayTitleBarInteraction,
    #[cfg(target_os = "macos")]
    title_bar_zoom_guard: Option<macos_titlebar_zoom::Registration>,
    clipboard: clipboard::HostClipboard,
    accessibility: accessibility::HostAccessibility,
}

impl<'a, U: EuiApplication> HostState<'a, U> {
    async fn new(
        window: Arc<Window>,
        clear_color: Color,
        title_bar_style: WindowTitleBarStyle,
    ) -> anyhow::Result<Self> {
        Self::new_with_app(window, clear_color, title_bar_style, U::init())
            .await
            .map_err(|(error, _app)| error)
    }

    async fn new_with_app(
        window: Arc<Window>,
        clear_color: Color,
        title_bar_style: WindowTitleBarStyle,
        mut app: U,
    ) -> Result<Self, (anyhow::Error, U)> {
        #[cfg(not(target_arch = "wasm32"))]
        app.attach_host_window(Arc::downgrade(&window));
        #[cfg(target_arch = "wasm32")]
        let _ = title_bar_style;
        #[cfg(target_os = "macos")]
        let title_bar_zoom_guard = if title_bar_style == WindowTitleBarStyle::Overlay {
            match macos_titlebar_zoom::register(&window) {
                Ok(registration) => Some(registration),
                Err(error) => return Err((error, app)),
            }
        } else {
            None
        };
        let bootstrap = match initialize_with_optional_features(
            Arc::clone(&window),
            U::gpu_requirements(),
            U::optional_gpu_features(),
        )
        .await
        {
            Ok(bootstrap) => bootstrap,
            Err(error) => return Err((error.into(), app)),
        };
        if bootstrap
            .context
            .device_resources()
            .budget()
            .limits()
            .max_inflight_frames
            < 2
        {
            return Err((
                anyhow::anyhow!(
                    "EUI host requires at least two in-flight GPU frame slots (upload and presentation)"
                ),
                app,
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let gpu_completion = GpuCompletionGuard(bootstrap.context.device_resources().clone());
        let scale = window.scale_factor() as f32;
        let logical_size = Vec2::new(
            bootstrap.config.width as f32 / scale,
            bootstrap.config.height as f32 / scale,
        );
        let physical_size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        #[cfg(target_arch = "wasm32")]
        let validation = bootstrap
            .context
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = match UiMeshRenderer::try_new_with_format(
            &bootstrap.context,
            bootstrap.config.format,
        ) {
            Ok(renderer) => renderer,
            Err(error) => return Err((error.into(), app)),
        };
        renderer.update_viewport(
            &bootstrap.context,
            logical_size.x.round() as u32,
            logical_size.y.round() as u32,
        );

        #[cfg(target_arch = "wasm32")]
        if let Some(error) = validation.pop().await {
            return Err((
                anyhow::anyhow!("UI GPU initialization failed: {error}"),
                app,
            ));
        }

        // Keep CPU atlas growth within the actual device limit before any upload.
        let font_limits = {
            let shared = app.runtime().font_atlas();
            let mut font = shared.borrow_mut();
            let mut limits = font.limits();
            limits.max_dimension = limits
                .max_dimension
                .min(bootstrap.context.caps().max_texture_dimension_2d);
            font.set_limits(limits)
        };
        if let Err(error) = font_limits {
            return Err((error.into(), app));
        }
        let image_limits = {
            let images = app.runtime().image_atlas();
            let mut images = images.borrow_mut();
            let mut limits = images.limits();
            limits.max_dimension = limits
                .max_dimension
                .min(bootstrap.context.caps().max_texture_dimension_2d);
            images.set_limits(limits)
        };
        if let Err(error) = image_limits {
            return Err((error.into(), app));
        }
        let initial_font_error = {
            let atlas = app.runtime().font_atlas();
            let error = atlas.borrow_mut().take_error();
            error
        };
        if let Some(error) = initial_font_error {
            return Err((error.into(), app));
        }
        app.runtime_mut().scene_mut().invalidate_surface_residency();
        app.invalidate_detached_ui_surface_residency();
        app.runtime_mut().set_scale_factor(scale);
        if let Err(error) = renderer
            .try_update_font_atlas(&bootstrap.context, &app.runtime().font_atlas())
            .and_then(|()| {
                renderer.try_update_image_atlas(&bootstrap.context, &app.runtime().image_atlas())
            })
        {
            return Err((error.into(), app));
        }

        let mut input = InputManager::new();
        let config = U::input_config_source()
            .map(InputConfig::from_ron_str)
            .transpose()
            .map(|config| config.unwrap_or_else(U::input_config));
        if let Err(error) = config.and_then(|config| input.apply_config(config)) {
            return Err((error.into(), app));
        }
        input.set_pointer_scale_factor(scale);
        app.runtime_mut().scene_mut().reset_clipboard_session();
        let clipboard = clipboard::HostClipboard::new(&window);
        let accessibility =
            accessibility::HostAccessibility::new(&window, U::native_accessibility_enabled());
        let uploads = match UploadScheduler::shared(bootstrap.context.device_resources()) {
            Ok(uploads) => uploads,
            Err(error) => return Err((error.into(), app)),
        };
        #[cfg(not(target_arch = "wasm32"))]
        let retained_layer_override = match std::env::var("CELL_UI_RETAINED_LAYER").ok().as_deref()
        {
            Some("0") => Some(false),
            Some("1") => Some(true),
            _ => None,
        };
        #[cfg(target_arch = "wasm32")]
        let retained_layer_override = None;
        let mut state = Self {
            input_trace: Default::default(),
            mesh_provenance: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            startup_visibility: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            _gpu_completion: gpu_completion,
            window,
            bootstrap,
            renderer,
            retained_layer_override,
            surface_cache: Default::default(),
            surface_settling: Default::default(),
            app,
            physical_size,
            logical_size,
            cursor_icon: None,
            #[cfg(target_os = "macos")]
            scrub_cursor: None,
            input,
            clear_color,
            #[cfg(target_os = "macos")]
            drawable_recovery: Default::default(),
            last_frame_seconds: frame_time_seconds(),
            current_frame_interval_ms: 0.0,
            has_uploaded_mesh: false,
            animations_active: false,
            gpu_submission_deferred: false,
            ui_preparation_retry: Default::default(),
            ui_font_preparation: Default::default(),
            ui_font_previous_title: None,
            #[cfg(target_os = "macos")]
            ui_font_native_title: Default::default(),
            viewport_preparation: HostViewportPreparation {
                target: Some(host_viewport_target(logical_size)),
                ..Default::default()
            },
            #[cfg(target_arch = "wasm32")]
            deferred_surface_configuration: Default::default(),
            upload_completion_generation: uploads.completion_generation(),
            readback_generation: None,
            readback_was_pending: false,
            submitted_readbacks: Vec::new(),
            uploads,
            resource_ready_pending: false,
            resource_upload_waiting_for_slot: false,
            #[cfg(target_arch = "wasm32")]
            resource_completion_wake_armed: Arc::new(AtomicBool::new(false)),
            #[cfg(not(target_arch = "wasm32"))]
            overlay_title_bar: OverlayTitleBarInteraction::new(title_bar_style),
            #[cfg(target_os = "macos")]
            title_bar_zoom_guard,
            clipboard,
            accessibility,
        };
        state.update_ui(&InputFrame::default());
        Ok(state)
    }

    /// Called only inside the installed desktop event handler, after AX and the
    /// host waker attach. Repeated Resumed events never reactivate the window.
    #[cfg(not(target_arch = "wasm32"))]
    fn publish_startup_visibility(&mut self) -> Option<bool> {
        let window = &self.window;
        let focused = self.startup_visibility.publish(
            || {
                #[cfg(target_os = "macos")]
                window.set_visible(true);
            },
            || window.has_focus(),
            &mut self.input,
        );
        if let Some(focused) = focused {
            log::debug!(target: "cell_host_trace", "window={:?} startup handler_ready=true visible={:?} actual_focus={} input_focus={:?} mono_ms={:.3}", window.id(), window.is_visible(), focused, self.input.observed_window_focus(), frame_time_seconds() * 1000.0);
            window.request_redraw();
        }
        focused
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn into_app(self) -> U {
        self.app
    }

    fn collect_input(&mut self, event: &WindowEvent) {
        let before = self.input.pending_ui_event_count();
        self.route_pending_accessibility();
        self.clipboard.collect_commands(&mut self.input);
        self.clipboard.observe_input(event);
        self.accessibility.observe_input(event);
        #[cfg(not(target_arch = "wasm32"))]
        if self.handle_overlay_title_bar_event(event) {
            return;
        }
        self.input.handle_window_event(event);
        if input_trace::InputTrace::enabled()
            && let Some(kind) = input_trace::kind(event)
        {
            self.input_trace.received(
                kind,
                frame_time_seconds() * 1000.0,
                before,
                self.input.pending_ui_event_count(),
                self.window.has_focus(),
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn handle_overlay_title_bar_event(&mut self, event: &WindowEvent) -> bool {
        if !self.overlay_title_bar.enabled {
            return false;
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self.window.scale_factor() as f32;
                self.overlay_title_bar.cursor_position = Some(Vec2::new(
                    position.x as f32 / scale,
                    position.y as f32 / scale,
                ));
                false
            }
            WindowEvent::CursorLeft { .. } => {
                self.overlay_title_bar.cursor_position = None;
                false
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let Some(position) = self.overlay_title_bar.cursor_position else {
                    return false;
                };
                let hit = self.app.window_chrome_hit_test(position, self.logical_size);
                let drag_region = hit == WindowChromeHitTest::DragRegion;
                match self
                    .overlay_title_bar
                    .register_click(position, Instant::now(), drag_region)
                {
                    Some(OverlayTitleBarAction::BeginDrag) => {
                        if let Err(error) = self.window.drag_window() {
                            log::warn!("failed to begin native window drag: {error}");
                        }
                        true
                    }
                    Some(OverlayTitleBarAction::ToggleMaximize) => {
                        #[cfg(target_os = "macos")]
                        let _explicit_zoom = self
                            .title_bar_zoom_guard
                            .as_ref()
                            .map(macos_titlebar_zoom::Registration::allow_explicit_zoom);
                        self.window.set_maximized(!self.window.is_maximized());
                        true
                    }
                    None => false,
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } if self.overlay_title_bar.consume_left_release => {
                self.overlay_title_bar.consume_left_release = false;
                true
            }
            _ => false,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn request_native_input_redraw(&mut self, event: &WindowEvent) {
        if !window_event_needs_ui_frame(event) {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if matches!(event, WindowEvent::CursorMoved { .. })
                && self.drawable_recovery.defer_cursor_move(Instant::now())
            {
                return;
            }
            self.drawable_recovery.reset();
        }
        self.window.request_redraw();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn begin_native_redraw(&mut self) {
        #[cfg(target_os = "macos")]
        self.drawable_recovery.reset();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn service_native_cursor_redraw(&mut self, _active: bool) -> ControlFlow {
        #[cfg(target_os = "macos")]
        match self.drawable_recovery.service(_active, Instant::now()) {
            macos_drawable_recovery::CursorWake::WaitUntil(deadline) => {
                return ControlFlow::WaitUntil(deadline);
            }
            macos_drawable_recovery::CursorWake::Redraw => self.window.request_redraw(),
            macos_drawable_recovery::CursorWake::Idle => {}
        }
        ControlFlow::Wait
    }

    fn reset_frame_clock(&mut self) {
        self.last_frame_seconds = frame_time_seconds();
    }

    fn advance_frame(&mut self) {
        log::debug!(target: "cell_host_trace", "window={:?} advance_frame pending_input={}", self.window.id(), self.input.pending_ui_event_count());
        let now = frame_time_seconds();
        let delta = (now - self.last_frame_seconds).max(0.0) as f32;
        self.last_frame_seconds = now;
        self.current_frame_interval_ms = f64::from(delta) * 1_000.0;
        self.route_pending_accessibility();
        self.clipboard.collect_commands(&mut self.input);
        let mut input = self.input.next_frame_with_delta(delta);
        self.input_trace.begin(input.ui_mut());
        let _trace_scope = eui::input_diagnostics::scoped_batch(input.ui().diagnostic_batch());
        self.input_trace.log_received(
            self.window.id(),
            input.ui().events().len(),
            frame_time_seconds() * 1000.0,
        );
        self.update_ui(&input);
    }

    fn route_pending_accessibility(&mut self) {
        if self.ui_font_preparation.error().is_some() {
            drop(self.accessibility.take_actions());
            return;
        }
        let requests = self.accessibility.take_actions();
        let position = self.input.pending_ui_event_count();
        for request in requests.iter().take(if input_trace::InputTrace::enabled() {
            64
        } else {
            0
        }) {
            self.input_trace.received(
                "accessibility",
                frame_time_seconds() * 1000.0,
                position,
                position,
                self.window.has_focus(),
            );
            log::debug!(target: "cell_host_trace", "window={:?} AX received target={:?} kind={:?} at_input={} actual_focus={} mono_ms={:.3}", self.window.id(), request.target, request.action.kind(), position, self.window.has_focus(), frame_time_seconds() * 1000.0);
        }
        route_accessibility_actions(&mut self.app, requests, position);
    }

    fn update_ui(&mut self, input: &InputFrame) {
        if self.ui_font_preparation.error().is_some() {
            ui_font_preparation::forward_actual_focus(
                &mut self.app,
                Some(input.ui()),
                self.input.observed_window_focus(),
            );
            self.input.retire_content_input();
            for completion in self.clipboard.take_completions() {
                self.app.complete_clipboard(completion);
            }
            self.try_font_recovery();
            return;
        }
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        for completion in self.clipboard.take_completions() {
            self.app.complete_clipboard(completion);
        }
        self.app.process_input(input, self.logical_size);
        if let Some(text) = self.app.take_clipboard_text() {
            let request = self
                .app
                .runtime_mut()
                .scene_mut()
                .request_clipboard_copy(text);
            self.clipboard.execute(request, &self.window);
        }

        let ui_started = log::log_enabled!(target: "cell_host_trace", log::Level::Debug)
            .then(frame_time_seconds);
        if self.app.ui_debug_mode() != UiDebugMode::Normal {
            self.app
                .runtime_mut()
                .scene_mut()
                .invalidate_surface_residency();
        }
        let frame = self.app.update(input.ui(), self.logical_size);
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        if input_trace::InputTrace::enabled()
            && (!input.ui().events().is_empty() || !frame.actions.is_empty())
        {
            eui::input_diagnostics::emit(
                "app_result",
                format_args!(
                    "window={:?} mono_ms={:.3} actual_focus={} input_focus={:?} actions={} ui_events={} mesh_changed={}",
                    self.window.id(),
                    frame_time_seconds() * 1000.0,
                    self.window.has_focus(),
                    self.input.observed_window_focus(),
                    frame.actions.len(),
                    frame.ui_events.len(),
                    frame.mesh_changed
                ),
            );
            for action in frame.actions.iter().take(64) {
                eui::input_diagnostics::emit(
                    "ui_action",
                    format_args!(
                        "window={:?} source={:?} kind={:?} sensitive={}",
                        self.window.id(),
                        action.source,
                        action.kind,
                        action.sensitive
                    ),
                );
            }
        }
        let ui_timings = frame.timings;
        for report in &frame.clipboard_reports {
            if matches!(
                report.status,
                eui::ClipboardStatus::Failed(_) | eui::ClipboardStatus::Rejected(_)
            ) {
                log::warn!(
                    "clipboard {:?} {:?}: {:?}",
                    report.id,
                    report.operation,
                    report.status
                );
            }
        }
        let cursor = frame.cursor_icon;
        let ime = frame.ime_position;
        let requests = frame.clipboard_requests.clone();
        let animations_active = frame.animations_active;
        let output = self.app.process_frame(frame, self.logical_size);
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        // Requests already accepted by this coherent CPU frame retain their
        // one-shot completion path even if subsequent GPU admission is Busy.
        for request in requests {
            self.clipboard.execute(request, &self.window);
        }
        #[cfg(target_os = "macos")]
        if let Some(guard) = &self.title_bar_zoom_guard {
            guard.update_regions(
                self.app
                    .window_chrome_interactive_regions(self.logical_size),
            );
        }
        log::debug!(target: "cell_host_trace", "window={:?} update_ui input_events={} mesh_changed={} vertices={} indices={} glyphs={} ui_ms={:.3} layout_passes={} base_mesh_reused={} layout_ms={:.3} interaction_ms={:.3} mesh_ms={:.3}",
            self.window.id(), input.ui().events().len(), output.mesh_changed,
            output.mesh.vertices.len(), output.mesh.indices.len(), output.mesh.glyphs.len(),
            ui_started.map_or(0., |start| (frame_time_seconds() - start).max(0.) * 1000.),
            ui_timings.layout_passes, ui_timings.base_mesh_reused,
            ui_timings.layout.as_secs_f64() * 1000., ui_timings.interaction.as_secs_f64() * 1000.,
            ui_timings.mesh.as_secs_f64() * 1000.);

        // `process_frame` may mutate widgets after `frame.animations_active`
        // was sampled (for example, a command opening a Drawer). Re-read the
        // retained scene before putting a dirty-only host to sleep.
        self.animations_active = animations_active
            || self.clipboard.has_completions()
            || self.accessibility.needs_frame()
            || self.app.runtime().needs_frame()
            || self.app.needs_continuous_redraw();
        self.renderer.begin_frame();

        self.mesh_provenance
            .observe_cpu(output.mesh_changed, self.input_trace.batch);
        let mesh = (output.mesh_changed || !self.has_uploaded_mesh).then_some(output.mesh.as_ref());
        let had_pending_frames = self
            .bootstrap
            .context
            .device_resources()
            .has_pending_frames();
        match self.renderer.prepare_frame(
            &self.bootstrap.context,
            &self.app.runtime().font_atlas(),
            &self.app.runtime().image_atlas(),
            mesh,
        ) {
            Ok(()) => {
                self.has_uploaded_mesh = true;
                if mesh.is_some() {
                    // Retries preserve the batch that actually produced this CPU mesh.
                    self.mesh_provenance.preparation_succeeded();
                }
                self.ui_preparation_retry.prepared();
                if let Some(cursor) = cursor {
                    self.apply_cursor(cursor);
                }
                self.clipboard.publish(self.app.clipboard_context());
                let app = &self.app;
                self.accessibility.publish(
                    accessibility_changed(app.accessibility_update_hint(), output.mesh_changed),
                    || app.accessibility_tree(),
                );
                self.apply_ime(ime);
            }
            Err(error) => {
                // Retain the previous coherent atlas/mesh frame. The next UI evaluation retries
                // even if its author-independent paint mesh has not changed again.
                self.has_uploaded_mesh = false;
                self.ui_preparation_retry
                    .rejected(error, had_pending_frames);
                if cfg!(target_arch = "wasm32")
                    && matches!(
                        error,
                        render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                            "submitted frame count exceeded"
                        )
                    )
                {
                    log::debug!("UI GPU preparation deferred: {error}");
                } else {
                    log::warn!("UI GPU preparation deferred: {error}");
                }
            }
        }
        log::debug!(target: "cell_host_trace", "window={:?} uploaded mesh_bytes={} atlas_bytes={}", self.window.id(), self.renderer.current_frame_stats(false).mesh_upload_bytes, self.renderer.current_frame_stats(false).atlas_upload_bytes);
    }

    fn take_font_error(&mut self, input: Option<&InputFrame>) -> Option<eui::FontLoadError> {
        ui_font_preparation::take_font_error(
            &mut self.app,
            input.map(InputFrame::ui),
            self.input.observed_window_focus(),
        )
    }

    fn reject_font_candidate(&mut self, error: eui::FontLoadError) {
        let first = self.ui_font_preparation.reject(error);
        self.input.retire_content_input();
        self.app.runtime_mut().retire_display_input();
        self.clipboard.publish(None);
        self.accessibility.publish(true, || None);
        drop(self.accessibility.take_actions());
        self.apply_ime(None);
        self.animations_active = false;
        self.ui_preparation_retry.prepared();
        if first {
            self.ui_font_previous_title = Some(self.window.title());
            self.window.set_title(&format!("UI 字体准备失败：{error}"));
            #[cfg(target_os = "macos")]
            if let Err(chrome_error) = self.ui_font_native_title.reveal(&self.window) {
                log::error!("font failure native title could not be revealed: {chrome_error}");
            }
            log::error!("UI candidate rejected; content input suspended: {error}");
            #[cfg(target_arch = "wasm32")]
            web::set_startup_status(&format!("UI 字体准备失败：{error}"));
            self.app.ui_preparation_failed(error);
            // One possible explicit application cleanup frame. No unchanged-content retry.
            self.window.request_redraw();
        }
    }

    fn try_font_recovery(&mut self) {
        if !self.ui_font_preparation.begin_recovery() {
            return;
        }
        let Some(output) = self.app.ui_preparation_recovery_frame(self.logical_size) else {
            return;
        };
        if let Some(error) = self.take_font_error(None) {
            self.reject_font_candidate(error);
            return;
        }
        self.renderer.begin_frame();
        match self.renderer.prepare_frame(
            &self.bootstrap.context,
            &self.app.runtime().font_atlas(),
            &self.app.runtime().image_atlas(),
            Some(output.mesh.as_ref()),
        ) {
            Ok(()) => {
                self.has_uploaded_mesh = true;
                self.mesh_provenance.observe_cpu(true, None);
                self.mesh_provenance.preparation_succeeded();
                self.ui_font_preparation.replacement_prepared();
            }
            Err(error) => {
                // This is not an ordinary content retry: input remains suspended.
                log::error!("UI failure status frame could not be prepared: {error}");
            }
        }
    }

    fn complete_font_recovery(&mut self) {
        if self.ui_font_preparation.error().is_none() {
            return;
        }
        if !self.ui_font_preparation.recovered() {
            return;
        }
        self.input.retire_content_input();
        self.clipboard.publish(self.app.clipboard_context());
        if let Some(title) = self.ui_font_previous_title.take() {
            self.window.set_title(&title);
        }
        #[cfg(target_os = "macos")]
        if let Err(error) = self
            .ui_font_native_title
            .restore_after_recovery(&self.window)
        {
            log::error!("recovered UI native title chrome could not be restored: {error}");
        }
        let app = &self.app;
        self.accessibility
            .publish(true, || app.accessibility_tree());
        #[cfg(target_arch = "wasm32")]
        web::clear_startup_status();
    }

    fn apply_cursor(&mut self, cursor: CursorIcon) {
        if self.cursor_icon == Some(cursor) {
            return;
        }
        self.cursor_icon = Some(cursor);
        self.window.set_cursor_visible(cursor != CursorIcon::Hidden);
        #[cfg(target_os = "macos")]
        if cursor == CursorIcon::HorizontalScrub
            && let Some(custom) = &self.scrub_cursor
        {
            self.window.set_cursor(custom.clone());
            return;
        }
        self.window.set_cursor(map_cursor(cursor));
    }

    fn apply_ime(&self, position: Option<Vec2>) {
        if let Some(position) = position {
            self.window.set_ime_allowed(true);
            self.window.set_ime_cursor_area(
                LogicalPosition::new(position.x as f64, position.y as f64),
                LogicalSize::new(1.0, 24.0),
            );
        } else {
            self.window.set_ime_allowed(false);
        }
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.resize_with_configuration(size, false);
    }

    fn resize_with_configuration(&mut self, size: PhysicalSize<u32>, force: bool) {
        if size.width == 0 || size.height == 0 {
            #[cfg(target_arch = "wasm32")]
            self.deferred_surface_configuration
                .request(self.physical_size, size, false);
            self.app.gpu_surface_unavailable();
            return;
        }
        let current = PhysicalSize::new(self.bootstrap.config.width, self.bootstrap.config.height);
        // WebGPU resets the canvas drawing buffer even for equal width/height
        // assignments. Duplicate Resize notifications need logical/DPR sync,
        // but must not clear a surface that already has the requested extent.
        #[cfg(not(target_arch = "wasm32"))]
        if surface_resize_requires_configuration(current, size, force) {
            resize_surface(&mut self.bootstrap, size);
        }
        #[cfg(target_arch = "wasm32")]
        self.deferred_surface_configuration
            .request(current, size, force);
        self.physical_size = size;
        let scale = self.window.scale_factor() as f32;
        self.logical_size = Vec2::new(size.width as f32 / scale, size.height as f32 / scale);
        self.input.set_pointer_scale_factor(scale);
        self.app.runtime_mut().set_scale_factor(scale);
        self.viewport_preparation
            .request(host_viewport_target(self.logical_size));
        if let Err(error) = self
            .viewport_preparation
            .prepare(&self.bootstrap.context, &mut self.renderer)
        {
            log::debug!(target: "cell_host_trace", "window={:?} viewport preparation deferred: {error}", self.window.id());
        }
        #[cfg(target_arch = "wasm32")]
        self.arm_resource_completion_wake();
    }

    fn reconfigure_surface(&mut self) {
        // Lost/Outdated surfaces require real reconfiguration even at the same extent.
        self.resize_with_configuration(self.physical_size, true);
    }

    /// Polls outside DeviceResources' allocation gate. In particular, a paused/occluded host
    /// must retire upload submissions without encoding another frame to do so.
    #[cfg(not(target_arch = "wasm32"))]
    fn poll_gpu_completions(&mut self, drawing_allowed: bool) -> bool {
        let resources = self.bootstrap.context.device_resources();
        if (resources.has_pending_frames() || self.submitted_readback_pending())
            && let Err(error) = resources.device().poll(wgpu::PollType::Poll)
        {
            log::error!("GPU completion poll failed: {error}");
        }
        self.collect_resource_completions(drawing_allowed);
        self.retry_deferred_gpu_frame(drawing_allowed);
        self.bootstrap
            .context
            .device_resources()
            .has_pending_frames()
            || self.submitted_readback_pending()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_and_schedule_native_frame(&mut self, scheduler: &mut FrameScheduler) -> ControlFlow {
        let pending = self.poll_gpu_completions(scheduler.is_active());
        // 等待在途提交回收时，让完成轮询唤醒窗口，避免 Max 模式空转重绘。
        if !self.gpu_submission_deferred {
            scheduler.request_redraw_if_due(&self.window);
        }
        native_frame_control_flow(
            scheduler,
            self.gpu_submission_deferred,
            pending,
            Instant::now(),
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn log_native_gpu_submission_error(
        &self,
        error: render::core::resource_budget::ResourceBudgetError,
    ) {
        if self.gpu_submission_deferred {
            log::debug!("GPU frame submission deferred: {error}");
        } else {
            log::error!("GPU frame submission rejected: {error}");
        }
    }

    fn submitted_readback_pending(&self) -> bool {
        if !self
            .bootstrap
            .context
            .device_resources()
            .budget()
            .is_valid()
        {
            return false;
        }
        let demand = self.app.gpu_frame_demand();
        self.submitted_readbacks
            .iter()
            .filter_map(std::sync::Weak::upgrade)
            .any(|signal| !signal.is_complete())
            || readback_generation_submitted(self.readback_generation, demand)
    }

    fn drain_retired_images(&mut self) {
        // Completion polling also reaches this method without rendering. Leave
        // the application's retirement queue intact while its replacement UI
        // is unprepared: the old presented mesh can still reference these IDs.
        // A terminal font failure suspends composition and permits cleanup.
        if !self.has_uploaded_mesh && self.ui_font_preparation.can_render() {
            return;
        }
        let before = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
            .then(|| self.renderer.external_images().stats());
        drain_external_image_retirements(&mut self.app, self.renderer.external_images_mut());
        if let Some(before) = before
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            let after = self.renderer.external_images().stats();
            if before != after {
                let usage = self
                    .bootstrap
                    .context
                    .device_resources()
                    .budget()
                    .usage_summary();
                log::debug!(target: "cell_load_metrics",
                    "event=external_retired window={:?} registered_images_before={} registered_bytes_before={} registered_images_after={} registered_bytes_after={} device_physical_declared_bytes={} submitted_frames={} inflight_physical_bytes=unrecorded scope=registry_and_device_ledger_not_rss",
                    self.window.id(), before.images, before.bytes, after.images, after.bytes, usage.physical_bytes, usage.submitted_frames);
            }
        }
    }

    fn collect_resource_completions(&mut self, drawing_allowed: bool) {
        self.drain_retired_images();
        let receipts_changed = self.app.retire_gpu_receipts();
        let completed = self
            .uploads
            .collect_completed()
            .saturating_add(self.uploads.collect_unused());
        let readback_pending = self.submitted_readback_pending();
        let readback_finished = self.readback_was_pending && !readback_pending;
        self.readback_was_pending = readback_pending;
        self.submitted_readbacks
            .retain(|signal| signal.upgrade().is_some_and(|signal| !signal.is_complete()));
        let generation = self.uploads.completion_generation();
        let completion_changed = generation != self.upload_completion_generation;
        self.upload_completion_generation = generation;
        let domain = self.bootstrap.context.device_resources();
        let queued = self.uploads.work_status().queued_jobs > 0;
        let admission_ready = self.resource_upload_waiting_for_slot
            && queued
            && host_has_upload_and_present_slots(
                domain.budget().stats().submitted_frames,
                domain.budget().limits().max_inflight_frames,
            )
            && self
                .uploads
                .can_pump(self.app.gpu_frame_resource_limits().upload_bytes);
        if !queued || !domain.budget().is_valid() || (admission_ready && drawing_allowed) {
            self.resource_upload_waiting_for_slot = false;
        }
        if resource_completion_redraw(
            drawing_allowed,
            completed > 0
                || completion_changed
                || admission_ready
                || readback_finished
                || receipts_changed,
            &mut self.resource_ready_pending,
        ) {
            self.window.request_redraw();
        }
        // A second batch may have been submitted while the first callback was armed. Keep
        // retirement waking even when an occluded window does not encode another frame.
        #[cfg(target_arch = "wasm32")]
        self.arm_resource_completion_wake();
    }

    #[cfg(target_arch = "wasm32")]
    fn arm_resource_completion_wake(&self) {
        if !self
            .bootstrap
            .context
            .device_resources()
            .budget()
            .is_valid()
        {
            return;
        }
        let needs_completion = self.uploads.work_status().inflight_batches > 0
            || ((self.ui_preparation_retry.pending() || self.viewport_preparation.pending())
                && self
                    .bootstrap
                    .context
                    .device_resources()
                    .has_pending_frames())
            || ((self.resource_upload_waiting_for_slot || self.gpu_submission_deferred)
                && self
                    .bootstrap
                    .context
                    .device_resources()
                    .has_pending_frames());
        if !needs_completion
            || self
                .resource_completion_wake_armed
                .swap(true, Ordering::AcqRel)
        {
            return;
        }
        let armed = self.resource_completion_wake_armed.clone();
        let window = Arc::downgrade(&self.window);
        // Only portable tokens and a weak window cross the callback. UploadScheduler retains
        // local WebGPU objects until collect_completed runs again on the host thread.
        self.bootstrap
            .context
            .queue()
            .on_submitted_work_done(move || {
                armed.store(false, Ordering::Release);
                if let Some(window) = window.upgrade() {
                    window.request_redraw();
                }
            });
    }

    fn retry_deferred_gpu_frame(&mut self, drawing_allowed: bool) {
        let resources = self.bootstrap.context.device_resources();
        let budget_valid = resources.budget().is_valid();
        let frames_pending = resources.has_pending_frames();
        let ui_ready =
            self.ui_preparation_retry
                .take_ready(drawing_allowed, budget_valid, frames_pending);
        let viewport_ready =
            self.viewport_preparation
                .take_ready(drawing_allowed, budget_valid, frames_pending);
        if !budget_valid {
            self.gpu_submission_deferred = false;
        } else if drawing_allowed
            && !frames_pending
            && (self.gpu_submission_deferred || ui_ready || viewport_ready)
        {
            // This is the one frame that was rejected, not a redraw for every pending fence.
            self.gpu_submission_deferred = false;
            self.window.request_redraw();
        }
    }

    fn defer_gpu_submission(&mut self, error: render::core::resource_budget::ResourceBudgetError) {
        let domain = self.bootstrap.context.device_resources();
        self.gpu_submission_deferred =
            host_submission_backpressure(error, domain.has_pending_frames());
        if self.gpu_submission_deferred {
            self.surface_cache.record_submission_deferred();
        }
        #[cfg(target_arch = "wasm32")]
        self.arm_resource_completion_wake();
    }

    fn render(&mut self) -> Result<HostFrameStats, HostRenderError> {
        let result = self.encode_and_present();
        if result.is_err() {
            // No-op if a Web frame submitted its offscreen work before reporting surface loss.
            self.surface_cache.finish_frame(&mut self.renderer, false);
            self.renderer.finish_retained_layer_frame(false);
        }
        result
    }

    fn encode_and_present(&mut self) -> Result<HostFrameStats, HostRenderError> {
        let timing = cfg!(not(target_arch = "wasm32"))
            && log::log_enabled!(target: "cell_host_gpu_timing", log::Level::Debug);
        let timestamp = || if timing { frame_time_seconds() } else { 0.0 };
        let started = timestamp();

        if !self.ui_font_preparation.can_render() {
            // Font failure suspends composition entirely, so retired application
            // images no longer need to be retained for another old-UI frame.
            self.drain_retired_images();
            return Err(HostRenderError::Font);
        }
        self.gpu_submission_deferred = false;
        self.resource_ready_pending = false;
        if let Err(error) =
            host_ui_frame_admission(self.has_uploaded_mesh, self.renderer.resource_error())
        {
            // CPU paint can switch a Blueprint from a baked GPU layer to CPU
            // nodes during a drag. If that outer mesh was not prepared, running
            // its producers would rewrite the old mesh's external images with
            // the new layer plan (missing or double-painted nodes). Keep the
            // last presented surface and its registry unchanged until the
            // existing preparation retry admits a complete replacement.
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        // Consume view retirements only with their matching prepared UI mesh.
        self.drain_retired_images();
        if let Some(error) = host_submission_admission(self.bootstrap.context.device_resources()) {
            // Do not enter producers (including newly opened offscreen UI views) while the
            // domain is already full. Keep the rejected frame and retry after real retirement.
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        let producer_completion_generation = self.uploads.completion_generation();
        let mut resource_budget = FrameResourceBudget::new(self.app.gpu_frame_resource_limits());
        let queued_at_frame_start = self.uploads.work_status().queued_jobs > 0;
        if queued_at_frame_start && resource_budget.limits().upload_bytes >= 4 {
            resource_budget
                .protect_scheduler_upload((resource_budget.limits().upload_bytes / 2).max(4))
                .expect("host scheduler share never exceeds the configured allowance");
        }
        // Retry the retained screen uniform before producers or UI composition.
        // This may itself submit one upload; the subsequent capacity preflight
        // still protects producers from constructing an unsubmitable batch.
        if let Err(error) = self
            .viewport_preparation
            .prepare(&self.bootstrap.context, &mut self.renderer)
        {
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        {
            let context = &self.bootstrap.context;
            // UI preparation can fill the tracked slots before this render call.
            // A producer's encoded completion guard is terminally abandoned if the
            // Host later discards that encoder. Defer before invoking any producer;
            // new_frame() only creates pins and does not admit a submission slot.
            if let Err(error) = host_surface_frame_admission(context.device_resources().budget()) {
                self.defer_gpu_submission(error);
                log::debug!(target: "cell_host_trace", "window={:?} producer frame deferred before encode: {error}", self.window.id());
                return Err(HostRenderError::Resources(error));
            }
        }
        // Debug GPU representation is created only at a real admitted render demand. The
        // viewport above is coherent; a failure never encodes the requested mode as success.
        // Creation uses mapped initial uniforms and adds no submission of its own.
        if let Err(error) = self.renderer.try_set_debug_mode(self.app.ui_debug_mode()) {
            self.defer_gpu_submission(error);
            log::debug!(target: "cell_host_trace", "window={:?} UI debug preparation rejected: {error}", self.window.id());
            return Err(HostRenderError::Resources(error));
        }
        #[cfg(target_os = "macos")]
        let metal_acquire_start =
            (self.bootstrap.adapter_info.backend == wgpu::Backend::Metal).then(Instant::now);
        let before_acquire = timestamp();
        let context = &self.bootstrap.context;
        #[cfg(not(target_arch = "wasm32"))]
        let output = match context
            .surface()
            .expect("EUI host requires a surface")
            .get_current_texture()
        {
            CurrentSurfaceTexture::Success(texture)
            | CurrentSurfaceTexture::Suboptimal(texture) => texture,
            error => {
                self.app.gpu_surface_unavailable();
                return Err(HostRenderError::Surface(error));
            }
        };
        let after_acquire = timestamp();
        #[cfg(target_os = "macos")]
        let metal_acquire_duration = metal_acquire_start.map(|start| start.elapsed());
        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("eui.host.frame.encoder"),
                });
        let mut pins = context
            .device_resources()
            .new_frame()
            .map_err(HostRenderError::Resources)?;
        self.app.encode_gpu_frame(&mut UiGpuFrame {
            context,
            encoder: &mut encoder,
            pins: &mut pins,
            images: self.renderer.external_images_mut(),
            resources: &mut resource_budget,
            logical_size: self.logical_size,
            physical_size: (self.physical_size.width, self.physical_size.height),
            scale_factor: self.window.scale_factor() as f32,
        });
        // The current main mesh uses direct paint until an earlier submission has
        // produced the matching pixels. Failure here can therefore keep drawing it.
        let scene = self.app.runtime().scene();
        if log::log_enabled!(target: "cell_ui_surface", log::Level::Debug) {
            for fallback in scene.surface_fallbacks() {
                log::debug!(target: "cell_ui_surface", "direct owner={:?} reason={:?}", fallback.owner, fallback.reason);
            }
        }
        let mut plans = scene.surface_plans().to_vec();
        self.app.gpu_ui_surface_plans(&mut plans);
        let graph = surface_graph::SurfaceGraph::build(&plans);
        let visible = graph
            .order
            .iter()
            .map(|index| plans[*index].image)
            .collect::<std::collections::HashSet<_>>();
        self.surface_cache
            .retain_surfaces(&mut self.renderer, |id| visible.contains(&id));
        self.surface_settling.retain(|id| visible.contains(&id));
        if !plans.is_empty() {
            // Optional surfaces cannot consume pin slots needed by the window itself.
            self.renderer
                .pin_frame(&mut pins)
                .map_err(HostRenderError::Resources)?;
        }
        let mut surface_receipts = Vec::new();
        let mut lost_sampled_surface = false;
        for index in graph.rejected {
            let plan = &plans[index];
            log::debug!(target: "cell_ui_surface",
                "direct owner={:?} generation={} reason=invalid_dependency_graph", plan.owner, plan.generation);
            self.surface_cache.record_graph_rejection();
            if plan.sampled {
                let changed = self.app.runtime_mut().scene_mut().set_surface_ready(
                    plan.image,
                    plan.generation,
                    false,
                );
                let detached_changed =
                    self.app
                        .gpu_ui_surface_ready(plan.image, plan.generation, false);
                self.animations_active |= changed || detached_changed;
                lost_sampled_surface |= changed;
            }
        }
        let mut encoded_surface = false;
        let mut frame_pixel_deferred = false;
        for index in graph.order {
            let plan = &plans[index];
            log::debug!(target: "cell_ui_surface",
                "plan owner={:?} sampled={} generation={} dependencies={}", plan.owner, plan.sampled,
                plan.generation, plan.dependencies.len());
            if self.surface_settling.changing(plan.image, plan.generation)
                && !plan.sampled
                && !graph.required.contains(&plan.image)
            {
                self.animations_active = true;
                continue;
            }
            use render::ui::surface_cache::{UiSurfaceError, UiSurfaceOutcome};
            match self.surface_cache.prepare_surface(
                context,
                &mut self.renderer,
                &mut encoder,
                &mut pins,
                &mut resource_budget,
                plan.into(),
            ) {
                Ok(outcome) => {
                    encoded_surface |= outcome == UiSurfaceOutcome::Encoded;
                    if outcome == UiSurfaceOutcome::Reused {
                        log::debug!(target: "cell_ui_surface",
                            "reused owner={:?} generation={}", plan.owner, plan.generation);
                    }
                    if outcome == UiSurfaceOutcome::Encoded || !plan.sampled {
                        surface_receipts.push((index, outcome));
                    }
                }
                Err(error) => {
                    frame_pixel_deferred |= matches!(error, UiSurfaceError::FramePixels);
                    log::debug!(target: "cell_ui_surface",
                        "direct owner={:?} generation={} reason={error:?}", plan.owner, plan.generation);
                    if plan.sampled
                        && self
                            .surface_cache
                            .frame_output(
                                self.renderer.surface_targets(),
                                plan.image,
                                plan.generation,
                            )
                            .is_none()
                    {
                        // Keep the previous presented window until its CPU mesh can
                        // fall back to direct paint against this device.
                        let changed = self.app.runtime_mut().scene_mut().set_surface_ready(
                            plan.image,
                            plan.generation,
                            false,
                        );
                        let detached_changed =
                            self.app
                                .gpu_ui_surface_ready(plan.image, plan.generation, false);
                        self.animations_active |= changed || detached_changed;
                        lost_sampled_surface |= changed;
                    }
                }
            }
        }
        self.animations_active |= frame_pixel_deferred && encoded_surface;
        if lost_sampled_surface {
            self.window.request_redraw();
            return Err(HostRenderError::SurfaceRepaint);
        }
        let (external_images, surface_targets) =
            self.renderer.external_images_and_surface_targets();
        self.app
            .encode_gpu_frame_after_ui_surfaces(&mut UiSurfaceGpuFrame {
                frame: UiGpuFrame {
                    context,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    images: external_images,
                    resources: &mut resource_budget,
                    logical_size: self.logical_size,
                    physical_size: (self.physical_size.width, self.physical_size.height),
                    scale_factor: self.window.scale_factor() as f32,
                },
                surfaces: &self.surface_cache,
                surface_targets,
            });
        if let render::core::frame_resources::RendererPreparationOutcome::Deferred(error) =
            resource_budget.renderer_preparation_outcome()
        {
            // The producer captured real pending submissions at rejection. Do not
            // resample here: their callbacks may already have retired those frames.
            // A successful old UI submission must not consume this recovery demand.
            self.ui_preparation_retry.rejected(error, true);
        }
        // Exactly one device scheduler pump after all visible producers consumed their shared
        // CPU allowance and reserved private uploads. Ready resources publish on a later encode.
        // Preserve readiness even if the subsequent pump itself is refused admission.
        let completed_before_pump = self.uploads.collect_completed();
        let available_cap = resource_budget.begin_upload_pump().map_err(|_| {
            HostRenderError::Resources(
                render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                    "host upload pump already consumed",
                ),
            )
        })?;
        let queued_before_pump = self.uploads.work_status().queued_jobs > 0;
        self.resource_upload_waiting_for_slot = queued_before_pump
            && available_cap >= 4
            && !host_has_upload_and_present_slots(
                context.device_resources().budget().stats().submitted_frames,
                context
                    .device_resources()
                    .budget()
                    .limits()
                    .max_inflight_frames,
            );
        let cap = if self.resource_upload_waiting_for_slot {
            0
        } else {
            available_cap
        };
        let report = match self.uploads.pump(cap) {
            Ok(report) => report,
            Err(error) => {
                log::warn!("shared GPU uploads deferred: {error}");
                render::core::upload_scheduler::UploadPumpReport {
                    blocked: Some(error),
                    ..Default::default()
                }
            }
        };
        resource_budget
            .finish_upload_pump(
                report.staging_bytes,
                report.payload_bytes,
                report.blocked.is_some() || (queued_before_pump && cap == 0),
            )
            .map_err(|_| {
                HostRenderError::Resources(
                    render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                        "invalid shared upload accounting",
                    ),
                )
            })?;
        let queued_after_pump = self.uploads.work_status().queued_jobs > 0;
        let queued_can_advance = queued_after_pump
            && host_has_upload_and_present_slots(
                context.device_resources().budget().stats().submitted_frames,
                context
                    .device_resources()
                    .budget()
                    .limits()
                    .max_inflight_frames,
            )
            && self.uploads.can_pump(resource_budget.limits().upload_bytes);
        let demand = self.app.gpu_frame_demand();
        let fairness_retry = host_resource_fairness_retry(
            queued_at_frame_start,
            queued_after_pump,
            resource_budget.limits().upload_bytes,
            available_cap,
            resource_budget.protected_scheduler_upload(),
            demand.budget_deferred,
        );
        log::debug!(target:"cell_host_trace", "window={:?} resources={:?} upload_pending={}", self.window.id(), resource_budget.stats(), report.pending_jobs);
        let completed_generation = self.uploads.completion_generation();
        self.animations_active |= resource_completion_epoch_progress(
            self.upload_completion_generation,
            producer_completion_generation,
            completed_generation,
        ) || completed_before_pump > 0
            || report.completed_batches > 0
            || fairness_retry
            || resource_budget.should_continue(demand, queued_can_advance);
        // A producer can discover a new error/status while encoding. Schedule its UI update
        // even when the pre-encode UI frame had no animation or pending host work.
        self.animations_active |= self.app.needs_continuous_redraw();
        self.renderer
            .pin_frame(&mut pins)
            .map_err(HostRenderError::Resources)?;
        // Producers and the shared upload pump can consume submission slots.
        // Check again before acquiring a Web swapchain texture: WebGPU presents
        // acquired textures automatically, even if we later abandon the frame.
        // An early acquire followed by backpressure can flash a cleared canvas.
        if let Err(error) = host_surface_frame_admission(context.device_resources().budget()) {
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(size) = self.deferred_surface_configuration.take_ready(
            self.has_uploaded_mesh,
            self.viewport_preparation.target.is_none(),
            true,
        ) {
            // ResizeObserver/ScaleChanged callbacks only record a request. Clear
            // the Web bitmap within this admitted render, immediately before acquire.
            resize_surface(&mut self.bootstrap, size);
        }
        let context = &self.bootstrap.context;
        #[cfg(target_arch = "wasm32")]
        let (output, surface_error) = match context
            .surface()
            .expect("EUI host requires a surface")
            .get_current_texture()
        {
            CurrentSurfaceTexture::Success(texture)
            | CurrentSurfaceTexture::Suboptimal(texture) => (Some(texture), None),
            error => (None, Some(error)),
        };
        #[cfg(not(target_arch = "wasm32"))]
        let output = Some(output);
        if let Some(output) = &output {
            let retained_enabled = self
                .retained_layer_override
                .unwrap_or_else(|| self.app.ui_retained_layer_enabled());
            self.renderer.set_retained_layer_enabled(retained_enabled);
            let physical_size = (self.physical_size.width, self.physical_size.height);
            if let Err(error) = self.renderer.prepare_retained_layer(
                context,
                &mut encoder,
                &mut pins,
                physical_size,
                self.clear_color,
            ) {
                log::debug!(
                    target: "cell_ui_surface",
                    "retained UI layer deferred to direct paint: {error}"
                );
            }
            let view = output
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.renderer
                .encode_to_view_with_grid(&mut encoder, &view, self.clear_color, None);
        }
        // Web surface acquisition can fail after producers encoded real work.
        // Submit the admitted offscreen commands even without a drawable, then
        // install their usual retirement signals below. Dropping that encoder
        // would mark valid Pathtrace batches abandoned on a transient surface loss.
        let before_submit = timestamp();
        if let Err(error) = context
            .device_resources()
            .submit_tracked(encoder.finish(), pins)
        {
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        self.renderer.finish_retained_layer_frame(true);
        self.surface_cache
            .mark_submitted(&mut self.renderer, context);
        for (index, outcome) in surface_receipts {
            let plan = &plans[index];
            let changed = self.app.runtime_mut().scene_mut().set_surface_ready(
                plan.image,
                plan.generation,
                true,
            );
            let detached_changed = self
                .app
                .gpu_ui_surface_ready(plan.image, plan.generation, true);
            self.animations_active |= changed || detached_changed;
            if outcome == render::ui::surface_cache::UiSurfaceOutcome::Encoded {
                let [width, height] = plan.physical_size;
                log::debug!(target: "cell_ui_surface",
                    "submitted owner={:?} generation={} pixels={width}x{height}", plan.owner, plan.generation);
            }
        }
        let surface_stats = self.surface_cache.stats();
        if !plans.is_empty() {
            log::debug!(target: "cell_ui_surface", "cache_totals {surface_stats:?}");
        }
        self.app.observe_ui_surface_stats(surface_stats);
        let after_submit = timestamp();
        // Include the coherent UI submission itself in the retirement boundary.
        // Registering before submit can wake while that old UI frame is still
        // in flight, making an idle preparation retry observe its own pressure.
        #[cfg(target_arch = "wasm32")]
        self.arm_resource_completion_wake();
        // Bind notifications only to maps belonging to this successfully submitted encoder.
        // A completed-before-subscribe map still wakes once. Callbacks own no GPU handles.
        for signal in resource_budget.take_readback_signals() {
            let window = Arc::downgrade(&self.window);
            signal.on_complete(move || {
                if let Some(window) = window.upgrade() {
                    window.request_redraw();
                }
            });
            self.submitted_readbacks.push(Arc::downgrade(&signal));
        }
        if arm_readback_generation(&mut self.readback_generation, demand) {
            let window = Arc::downgrade(&self.window);
            context.queue().on_submitted_work_done(move || {
                if let Some(window) = window.upgrade() {
                    window.request_redraw();
                }
            });
        }
        self.readback_was_pending |= self.submitted_readback_pending();
        let before_present = timestamp();
        if let Some(output) = output {
            context.queue().present(output);
            self.app.gpu_frame_presented();
        }
        let after_present = timestamp();
        #[cfg(target_os = "macos")]
        if let Some(acquired_in) = metal_acquire_duration
            && macos_drawable_recovery::DrawableRecovery::needs_refresh_rate(acquired_in)
            && let Some(refresh) = self
                .window
                .current_monitor()
                .and_then(|monitor| monitor.refresh_rate_millihertz())
        {
            self.drawable_recovery
                .presented(acquired_in, Instant::now(), refresh);
        }
        if timing {
            let ms = |end, start| (end - start) * 1000.0;
            log::debug!(target: "cell_host_gpu_timing",
                "window={:?} pre_ms={:.3} acquire_ms={:.3} encode_ms={:.3} submit_ms={:.3} present_prep_ms={:.3} present_ms={:.3}",
                self.window.id(), ms(before_acquire, started), ms(after_acquire, before_acquire),
                ms(before_submit, after_acquire), ms(after_submit, before_submit),
                ms(before_present, after_submit), ms(after_present, before_present));
        }
        self.upload_completion_generation = completed_generation;
        #[cfg(target_arch = "wasm32")]
        if let Some(error) = surface_error {
            self.app.gpu_surface_unavailable();
            return Err(HostRenderError::Surface(error));
        }
        self.complete_font_recovery();
        if input_trace::InputTrace::enabled() {
            log::debug!(target: "cell_input_trace", "stage=frame_submitted window={:?} cpu_batch={:?} actual_ui_mesh_batch={:?} frame={} latest_input_hint={:?} ui_preparation_complete={} retained_old_ui_possible={} mono_ms={:.3} input_to_visible=unproven claim=queue_present_not_display_scanout", self.window.id(), self.input_trace.batch, self.mesh_provenance.prepared_batch(), self.input_trace.frame, self.input_trace.last_input_batch, self.has_uploaded_mesh, !self.has_uploaded_mesh, frame_time_seconds() * 1000.0);
        }
        log::debug!(target: "cell_host_trace", "window={:?} present result=Ok", self.window.id());
        let stats = HostFrameStats {
            frame_interval_ms: self.current_frame_interval_ms,
            cpu_frame_ms: (frame_time_seconds() - self.last_frame_seconds).max(0.0) * 1_000.0,
            ui: self.renderer.current_frame_stats(false),
            resources: resource_budget.stats(),
        };
        if log::log_enabled!(target: "cell_ui_surface", log::Level::Debug) {
            log::debug!(target: "cell_ui_surface",
                "present mono_ms={:.3} interval_ms={:.3} cpu_ms={:.3} mesh_upload={} atlas_upload={}",
                frame_time_seconds() * 1000.0, stats.frame_interval_ms, stats.cpu_frame_ms,
                stats.ui.mesh_upload_bytes, stats.ui.atlas_upload_bytes);
        }
        self.app.observe_host_frame(stats);
        Ok(stats)
    }
}

fn host_ui_frame_admission(
    ui_prepared: bool,
    preparation_error: Option<render::core::resource_budget::ResourceBudgetError>,
) -> Result<(), render::core::resource_budget::ResourceBudgetError> {
    use render::core::resource_budget::ResourceBudgetError;
    if ui_prepared {
        Ok(())
    } else {
        Err(
            preparation_error.unwrap_or(ResourceBudgetError::LimitExceeded(
                "surface requires complete UI preparation",
            )),
        )
    }
}

fn host_submission_admission(
    domain: &render::DeviceResources,
) -> Option<render::core::resource_budget::ResourceBudgetError> {
    use render::core::resource_budget::ResourceBudgetError;
    if !domain.budget().is_valid() {
        Some(ResourceBudgetError::DeviceLost)
    } else if !domain.has_submission_capacity() {
        Some(ResourceBudgetError::LimitExceeded(
            "submitted frame count exceeded",
        ))
    } else {
        None
    }
}

fn host_submission_backpressure(
    error: render::core::resource_budget::ResourceBudgetError,
    pending: bool,
) -> bool {
    use render::core::resource_budget::ResourceBudgetError;
    pending
        && matches!(
            error,
            ResourceBudgetError::Busy
                | ResourceBudgetError::LimitExceeded("submitted frame count exceeded")
        )
}

/// Host-thread preflight before producers append to the shared encoder. The
/// single later scheduler pump separately preserves a presentation slot; this
/// observation does not replace submit_tracked's final checked admission.
fn host_surface_frame_admission(
    budget: &render::core::resource_budget::DeviceBudget,
) -> Result<(), render::core::resource_budget::ResourceBudgetError> {
    use render::core::resource_budget::ResourceBudgetError;
    if !budget.is_valid() {
        return Err(ResourceBudgetError::DeviceLost);
    }
    if budget.submitted_frame_count() >= budget.limits().max_inflight_frames {
        return Err(ResourceBudgetError::LimitExceeded(
            "submitted frame count exceeded",
        ));
    }
    Ok(())
}

fn host_has_upload_and_present_slots(submitted: usize, limit: usize) -> bool {
    limit >= 2 && submitted <= limit - 2
}
fn host_resource_fairness_retry(
    queued_at_start: bool,
    queued_now: bool,
    total_cap: u64,
    remaining_cap: u64,
    protected: u64,
    budget_deferred: bool,
) -> bool {
    // A newly queued source can appear after dynamic work consumed this frame. Retry once:
    // the next frame sees it at the start and protects a scheduler share before any producer.
    (!queued_at_start && queued_now && total_cap >= 4 && remaining_cap < 4)
        // A cancelled/completed queue relinquishes its protected share on the next frame.
        || (queued_at_start && !queued_now && protected > 0 && budget_deferred)
}

fn arm_readback_generation(last: &mut Option<u64>, demand: FrameDemand) -> bool {
    if !demand.gpu_readback_pending
        || demand.gpu_readback_generation == 0
        || *last == Some(demand.gpu_readback_generation)
    {
        return false;
    }
    *last = Some(demand.gpu_readback_generation);
    true
}

fn readback_generation_submitted(last: Option<u64>, demand: FrameDemand) -> bool {
    // A newer map may complete first. The remaining older ticket was already
    // submitted and must still be polled, including while drawing is suspended.
    // A newly encoded newer ticket is armed only after its successful submission.
    demand.gpu_readback_pending
        && demand.gpu_readback_generation != 0
        && last.is_some_and(|submitted| demand.gpu_readback_generation <= submitted)
}

fn resource_completion_epoch_progress(
    last_seen: u64,
    before_producers: u64,
    after_producers: u64,
) -> bool {
    before_producers != last_seen || after_producers != before_producers
}

fn resource_completion_redraw(drawing_allowed: bool, completed: bool, pending: &mut bool) -> bool {
    *pending |= completed;
    if drawing_allowed && *pending {
        *pending = false;
        true
    } else {
        false
    }
}

fn window_event_needs_ui_frame(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Focused(_)
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_)
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::PinchGesture { .. }
            | WindowEvent::RotationGesture { .. }
            | WindowEvent::PanGesture { .. }
    )
}

fn map_cursor(icon: CursorIcon) -> WinitCursorIcon {
    match icon {
        CursorIcon::Default | CursorIcon::Hidden => WinitCursorIcon::Default,
        CursorIcon::Pointer => WinitCursorIcon::Pointer,
        CursorIcon::Grabbing => WinitCursorIcon::Grabbing,
        CursorIcon::Crosshair => WinitCursorIcon::Crosshair,
        CursorIcon::Text => WinitCursorIcon::Text,
        CursorIcon::HorizontalScrub | CursorIcon::EwResize => WinitCursorIcon::EwResize,
        CursorIcon::NsResize => WinitCursorIcon::NsResize,
        CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod ui_preparation_retry_gpu_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #[test]
    fn semantic_hint_preserves_legacy_policy_and_can_refresh_an_unchanged_mesh() {
        assert!(!super::accessibility_changed(None, false));
        assert!(super::accessibility_changed(None, true));
        assert!(super::accessibility_changed(Some(true), false));
        assert!(super::accessibility_changed(Some(true), true));
        assert!(!super::accessibility_changed(Some(false), true));
    }

    #[test]
    fn legacy_app_defaults_to_the_original_mesh_driven_accessibility_policy() {
        struct Legacy;
        impl super::EuiApplication for Legacy {
            fn init() -> Self {
                Self
            }
            fn runtime(&self) -> &eui::UiRuntime {
                unreachable!("no runtime needed for read-only default hint")
            }
            fn runtime_mut(&mut self) -> &mut eui::UiRuntime {
                unreachable!("no runtime needed for read-only default hint")
            }
            fn process_frame(&mut self, frame: eui::UiFrame, _: math::Vec2) -> super::FrameOutput {
                super::FrameOutput::new(frame.mesh, frame.mesh_changed)
            }
        }
        use super::EuiApplication;
        assert_eq!(Legacy.accessibility_update_hint(), None);
    }

    #[test]
    fn blueprint_drag_cursor_maps_to_native_grabbing() {
        assert_eq!(
            super::map_cursor(eui::CursorIcon::Pointer),
            super::WinitCursorIcon::Pointer
        );
        assert_eq!(
            super::map_cursor(eui::CursorIcon::Grabbing),
            super::WinitCursorIcon::Grabbing
        );
        assert_eq!(
            super::map_cursor(eui::CursorIcon::Crosshair),
            super::WinitCursorIcon::Crosshair
        );
        assert_eq!(
            super::map_cursor(eui::CursorIcon::Default),
            super::WinitCursorIcon::Default
        );
    }
    #[test]
    fn readback_generations_arm_once_without_swallowing_an_adjacent_ticket() {
        let mut last = None;
        let first = FrameDemand {
            gpu_readback_pending: true,
            gpu_readback_generation: 17,
            ..Default::default()
        };
        assert!(arm_readback_generation(&mut last, first));
        assert!(!arm_readback_generation(&mut last, first));
        assert!(arm_readback_generation(
            &mut last,
            FrameDemand {
                gpu_readback_generation: 18,
                ..first
            }
        ));
        assert!(!arm_readback_generation(
            &mut last,
            FrameDemand {
                gpu_readback_pending: false,
                ..first
            }
        ));
        assert!(!arm_readback_generation(
            &mut last,
            FrameDemand {
                gpu_readback_generation: 0,
                ..first
            }
        ));
    }
    #[test]
    fn older_submitted_readback_still_polls_after_newer_ticket_finishes() {
        let demand = FrameDemand {
            gpu_readback_pending: true,
            gpu_readback_generation: 17,
            ..Default::default()
        };
        assert!(!readback_generation_submitted(None, demand));
        assert!(!readback_generation_submitted(Some(16), demand));
        assert!(readback_generation_submitted(Some(17), demand));
        assert!(readback_generation_submitted(Some(18), demand));
        assert!(!readback_generation_submitted(
            Some(18),
            FrameDemand {
                gpu_readback_pending: false,
                ..demand
            }
        ));
        assert!(!readback_generation_submitted(
            Some(18),
            FrameDemand {
                gpu_readback_generation: 0,
                ..demand
            }
        ));
    }
    #[test]
    fn late_readback_receipt_hook_drains_while_drawing_is_suspended() {
        struct App {
            runtime: UiRuntime,
            ready: bool,
            pending: bool,
        }
        impl EuiApplication for App {
            fn init() -> Self {
                Self {
                    runtime: UiRuntime::new(eui::UiScene::new(eui::TextInput::new())),
                    ready: false,
                    pending: true,
                }
            }
            fn runtime(&self) -> &UiRuntime {
                &self.runtime
            }
            fn runtime_mut(&mut self) -> &mut UiRuntime {
                &mut self.runtime
            }
            fn process_frame(&mut self, frame: UiFrame, _: Vec2) -> FrameOutput {
                FrameOutput {
                    mesh: frame.mesh,
                    mesh_changed: frame.mesh_changed,
                }
            }
            fn service_host_work(&mut self) -> bool {
                panic!("receipt polling must not run author/application work")
            }
            fn retire_gpu_receipts(&mut self) -> bool {
                if self.pending && self.ready {
                    self.pending = false;
                    true
                } else {
                    false
                }
            }
        }
        let mut app = App::init();
        let mut redraw_pending = false;
        // Submission callback has already fired, but mapping is not ready yet.
        assert!(!resource_completion_redraw(
            false,
            app.retire_gpu_receipts(),
            &mut redraw_pending
        ));
        assert!(app.pending && !redraw_pending);
        // A later device poll makes the map ready with no ApplicationWork wake.
        app.ready = true;
        assert!(!resource_completion_redraw(
            false,
            app.retire_gpu_receipts(),
            &mut redraw_pending
        ));
        assert!(!app.pending && redraw_pending);
        assert!(!app.retire_gpu_receipts());
        assert!(resource_completion_redraw(true, false, &mut redraw_pending));
        assert!(!resource_completion_redraw(
            true,
            false,
            &mut redraw_pending
        ));
    }
    #[test]
    fn another_producer_cannot_consume_the_only_completion_wake() {
        // The host's own collector count is zero: view B already retired view A's batch.
        let mut pending = false;
        assert!(resource_completion_redraw(
            true,
            resource_completion_epoch_progress(4, 4, 5),
            &mut pending
        ));
        assert!(!resource_completion_redraw(
            true,
            resource_completion_epoch_progress(5, 5, 5),
            &mut pending
        ));
        // Retirement between frames remains visible even if it precedes the producer snapshot.
        assert!(resource_completion_epoch_progress(5, 6, 6));
        assert!(!resource_completion_redraw(
            false,
            resource_completion_epoch_progress(5, 6, 6),
            &mut pending
        ));
        assert!(resource_completion_redraw(true, false, &mut pending));
        assert!(!resource_completion_redraw(true, false, &mut pending));
    }

    #[test]
    fn application_event_proxy_meets_portable_host_waker_bounds() {
        fn require_send_sync<T: Send + Sync>() {}
        require_send_sync::<winit::event_loop::EventLoopProxy<super::HostUserEvent>>();
        require_send_sync::<super::HostWaker>();
    }

    #[test]
    fn completion_notification_retires_owner_work_once_without_continuous_redraw() {
        use super::{EuiApplication, HostUserEvent, HostWaker, application_work_requires_frame};
        use render::core::gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        struct CompletionApp {
            scheduler: Arc<GpuWorkScheduler>,
            client: GpuWorkClient,
            completed: Arc<AtomicBool>,
            service_calls: usize,
        }
        impl EuiApplication for CompletionApp {
            fn init() -> Self {
                let scheduler = Arc::new(GpuWorkScheduler::default());
                Self {
                    client: scheduler.register(GpuWorkPriority::Interactive),
                    scheduler,
                    completed: Arc::new(AtomicBool::new(false)),
                    service_calls: 0,
                }
            }
            fn runtime(&self) -> &eui::UiRuntime {
                panic!("completion servicing does not access UI/input")
            }
            fn runtime_mut(&mut self) -> &mut eui::UiRuntime {
                panic!("completion servicing does not access UI/input")
            }
            fn process_frame(&mut self, _: eui::UiFrame, _: math::Vec2) -> super::FrameOutput {
                panic!("completion servicing does not process UI frames")
            }
            fn set_host_waker(&mut self, wake: HostWaker) {
                self.client.set_waker(Some(wake));
            }
            fn service_host_work(&mut self) -> bool {
                self.service_calls += 1;
                self.completed.swap(false, Ordering::AcqRel)
            }
        }
        let mut app = CompletionApp::init();
        let owner = winit::window::WindowId::from(181);
        let other = winit::window::WindowId::from(182);
        let (send, receive) = std::sync::mpsc::channel();
        app.set_host_waker(Arc::new(move || {
            send.send(HostUserEvent::ApplicationWork(owner)).unwrap();
        }));
        let predecessor = app.scheduler.register(GpuWorkPriority::Interactive);
        let permit = predecessor.try_acquire().unwrap();
        assert!(app.client.try_acquire().is_none());
        assert!(receive.try_recv().is_err());
        let completed = app.completed.clone();
        // A producer callback publishes its result before the fair permit is
        // released. It sends only an event; the App is serviced at the Host.
        let completion = move || {
            completed.store(true, Ordering::Release);
            drop(permit);
        };
        completion();
        assert_eq!(app.service_calls, 0);
        let notified = match receive.try_recv().unwrap() {
            HostUserEvent::ApplicationWork(id) => id,
            #[cfg(target_os = "macos")]
            _ => panic!("unexpected platform event"),
        };
        assert!(!application_work_requires_frame(&mut app, other, notified));
        assert_eq!(app.service_calls, 0);
        assert!(app.completed.load(Ordering::Acquire));
        assert!(application_work_requires_frame(&mut app, owner, notified));
        assert_eq!(app.service_calls, 1);
        assert!(!application_work_requires_frame(&mut app, owner, notified));
        assert!(!app.needs_continuous_redraw());
        assert!(app.client.try_acquire().is_some());
        assert!(receive.try_recv().is_err());
    }

    #[test]
    fn surface_admission_rejects_full_ledger_before_producers_and_recovers_after_retirement() {
        use render::core::resource_budget::{
            DeviceBudget, DeviceBudgetLimits, FramePins, ResourceBudgetError,
        };
        let budget = DeviceBudget::new(179, DeviceBudgetLimits::default());
        let mut receipts = Vec::new();
        for _ in 0..budget.limits().max_inflight_frames {
            receipts.push(FramePins::new(&budget).unwrap().submit().unwrap());
        }
        // Opening pins is possible while full. It cannot be used as evidence
        // that calling a producer or constructing a sample batch is safe.
        assert!(FramePins::new(&budget).is_ok());
        let mut producer_calls = 0;
        if super::host_surface_frame_admission(&budget).is_ok() {
            producer_calls += 1;
        }
        assert_eq!(producer_calls, 0);
        assert_eq!(
            super::host_surface_frame_admission(&budget),
            Err(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded"
            ))
        );
        assert!(receipts.pop().unwrap().complete());
        super::host_surface_frame_admission(&budget).unwrap();
        assert!(!super::host_has_upload_and_present_slots(
            budget.submitted_frame_count(),
            budget.limits().max_inflight_frames
        ));
        // With just one slot free the later shared upload pump stays disabled,
        // leaving that slot for the coherent producer/UI submission.
        let frame = FramePins::new(&budget).unwrap().submit().unwrap();
        assert!(frame.complete());
        for receipt in receipts {
            assert!(receipt.complete());
        }
        budget.invalidate();
        assert_eq!(
            super::host_surface_frame_admission(&budget),
            Err(ResourceBudgetError::DeviceLost)
        );
    }

    #[test]
    fn upload_admission_preserves_a_present_slot_and_refuses_single_slot_domains() {
        assert!(!host_has_upload_and_present_slots(0, 0));
        assert!(!host_has_upload_and_present_slots(0, 1));
        assert!(host_has_upload_and_present_slots(0, 2));
        assert!(!host_has_upload_and_present_slots(1, 2));
        assert!(host_has_upload_and_present_slots(6, 8));
        assert!(!host_has_upload_and_present_slots(7, 8));
        assert!(!host_has_upload_and_present_slots(usize::MAX, usize::MAX));
    }
    #[test]
    fn newly_queued_or_released_share_gets_one_fairness_retry_without_an_idle_loop() {
        assert!(host_resource_fairness_retry(false, true, 1000, 0, 0, false));
        assert!(!host_resource_fairness_retry(
            true, true, 1000, 0, 500, false
        ));
        assert!(!host_resource_fairness_retry(false, true, 0, 0, 0, false));
        assert!(!host_resource_fairness_retry(false, true, 3, 3, 0, false));
        assert!(host_resource_fairness_retry(
            true, false, 1000, 500, 500, true
        ));
        assert!(!host_resource_fairness_retry(
            false, false, 1000, 1000, 0, true
        ));
    }
    #[test]
    fn default_clipboard_hooks_preserve_outer_scene_session_and_completion() {
        use eui::Widget;
        struct App(UiRuntime);
        impl EuiApplication for App {
            fn init() -> Self {
                let mut input = eui::TextInput::new();
                input.set_text("old");
                input.select_all();
                let id = input.id();
                let mut scene = eui::UiScene::new(input);
                scene.request_focus(id);
                scene.update(Vec2::new(200., 50.), eui::UiInput::default());
                Self(UiRuntime::new(scene))
            }
            fn runtime(&self) -> &UiRuntime {
                &self.0
            }
            fn runtime_mut(&mut self) -> &mut UiRuntime {
                &mut self.0
            }
            fn process_frame(&mut self, frame: UiFrame, _: Vec2) -> FrameOutput {
                FrameOutput {
                    mesh: frame.mesh,
                    mesh_changed: frame.mesh_changed,
                }
            }
        }
        let mut app = App::init();
        let context = app.clipboard_context().unwrap();
        assert_eq!(context.0, app.runtime().scene().clipboard_session());
        assert_eq!(context.2.selected_text.as_deref(), Some("old"));
        let mut frame = app.runtime_mut().scene_mut().update_with_event(
            Vec2::new(200., 50.),
            eui::UiInput::default(),
            eui::UiEventKind::Command(eui::UiCommandEvent {
                command: eui::UiCommand::Paste,
                text: None,
            }),
        );
        let request = frame.clipboard_requests.remove(0);
        app.complete_clipboard(request.completion(Ok(Some("new".into()))));
        app.runtime_mut()
            .scene_mut()
            .update(Vec2::new(200., 50.), eui::UiInput::default());
        assert_eq!(
            app.runtime()
                .scene()
                .root()
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text(),
            "new"
        );
    }
    use super::*;

    #[test]
    fn resource_completion_coalesces_into_one_redraw_and_waits_through_pause() {
        let mut pending = false;
        assert!(!resource_completion_redraw(false, true, &mut pending));
        assert!(!resource_completion_redraw(false, true, &mut pending));
        assert!(pending);
        assert!(resource_completion_redraw(true, false, &mut pending));
        assert!(!pending);
        assert!(!resource_completion_redraw(true, false, &mut pending));
        assert!(resource_completion_redraw(true, true, &mut pending));
        assert!(!resource_completion_redraw(true, false, &mut pending));
    }

    #[test]
    fn idle_pending_resources_do_not_create_an_animation_or_budget_retry_loop() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        let mut budget = FrameResourceBudget::default();
        let demand = FrameDemand {
            cpu_preparation_pending: true,
            ..Default::default()
        };
        budget.begin_upload_pump().unwrap();
        budget.finish_upload_pump(0, 0, true).unwrap();
        scheduler.set_continuous_redraw(budget.should_continue(demand, true));
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
        // A fresh completion is a one-shot readiness wake even though execution stays paused.
        let mut pending = false;
        assert!(resource_completion_redraw(true, true, &mut pending));
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
        // Another CPU pack chunk is useful frame work without inventing a runtime animation.
        let mut next = FrameResourceBudget::default();
        next.report_cpu_prepared(88).unwrap();
        scheduler.set_continuous_redraw(next.should_continue(demand, false));
        assert_ne!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn deferred_web_surface_keeps_old_bitmap_until_complete_admitted_frame() {
        let current = winit::dpi::PhysicalSize::new(3420, 1792);
        let next = winit::dpi::PhysicalSize::new(1563, 1000);
        let mut pending = super::DeferredSurfaceConfiguration::default();
        pending.request(current, next, false);
        assert!(pending.pending());
        assert!(pending.needs_complete_frame());
        assert_eq!(pending.take_ready(false, true, true), None);
        assert_eq!(pending.take_ready(true, false, true), None);
        assert_eq!(pending.take_ready(true, true, false), None);
        assert_eq!(pending.target, Some(next));
        assert!(pending.needs_complete_frame());
        assert_eq!(pending.take_ready(true, true, true), Some(next));
        assert!(!pending.pending());
        assert!(!pending.needs_complete_frame());
        assert_eq!(pending.take_ready(true, true, true), None);
    }

    #[test]
    fn deferred_web_surface_coalesces_resize_and_retains_forced_recovery() {
        let current = winit::dpi::PhysicalSize::new(3420, 1792);
        let mut pending = super::DeferredSurfaceConfiguration::default();
        pending.request(current, winit::dpi::PhysicalSize::new(2500, 1600), false);
        pending.request(current, current, false);
        assert!(
            !pending.pending(),
            "resize back to actual extent must not reset the bitmap"
        );
        pending.request(current, current, true);
        pending.request(current, current, false);
        assert!(
            pending.pending(),
            "trailing Resize cannot swallow Lost recovery"
        );
        assert_eq!(pending.take_ready(true, true, false), None);
        assert_eq!(pending.take_ready(true, true, true), Some(current));
        pending.request(current, winit::dpi::PhysicalSize::new(0, 0), false);
        assert!(!pending.pending());
    }

    #[test]
    fn same_size_surface_recovery_uses_bounded_deadline_then_returns_to_dirty_idle() {
        use super::{
            FramePolicy, FrameScheduler, retry_occluded_surface,
            surface_resize_requires_configuration,
        };
        let size = winit::dpi::PhysicalSize::new(3420, 1792);
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert!(matches!(
            scheduler.control_flow(),
            winit::event_loop::ControlFlow::Wait
        ));
        // Lost/Outdated require configuration and a subsequent frame, although
        // winit will not emit Resized for an unchanged observer extent.
        assert!(surface_resize_requires_configuration(size, size, true));
        retry_occluded_surface(&mut scheduler);
        for _ in 0..128 {
            // Production repeated recovery uses unchanged setter values, so
            // FrameScheduler retains its already advanced 10fps deadline.
            retry_occluded_surface(&mut scheduler);
            assert_eq!(scheduler.frame_policy(), FramePolicy::fixed(10));
            assert!(matches!(
                scheduler.control_flow(),
                winit::event_loop::ControlFlow::WaitUntil(_)
            ));
        }
        // All three Host success branches already restore these App values.
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert!(matches!(
            scheduler.control_flow(),
            winit::event_loop::ControlFlow::Wait
        ));
    }

    #[test]
    fn same_extent_resize_preserves_canvas_but_forced_surface_recovery_configures() {
        let current = winit::dpi::PhysicalSize::new(3420, 1792);
        assert!(!super::surface_resize_requires_configuration(
            current, current, false
        ));
        assert!(super::surface_resize_requires_configuration(
            current, current, true
        ));
        assert!(super::surface_resize_requires_configuration(
            current,
            winit::dpi::PhysicalSize::new(2500, 1600),
            false
        ));
        assert!(!super::surface_resize_requires_configuration(
            current,
            winit::dpi::PhysicalSize::new(0, 0),
            true
        ));
        // A same physical extent can still need a new screen uniform after DPR changes.
        let before = super::host_viewport_target(math::Vec2::new(3420. / 2., 1792. / 2.));
        let after = super::host_viewport_target(math::Vec2::new(3420. / 1.25, 1792. / 1.25));
        assert_eq!(before, math::Vec2::new(1710., 896.));
        assert_eq!(after, math::Vec2::new(2736., 1434.));
        assert_ne!(before, after);
    }

    #[test]
    fn viewport_retry_survives_mesh_success_and_occlusion_with_latest_target() {
        use render::core::resource_budget::ResourceBudgetError;
        let mut viewport = super::HostViewportPreparation::default();
        viewport.request(math::Vec2::new(1710., 947.));
        viewport.retry.rejected(
            ResourceBudgetError::LimitExceeded("submitted frame count exceeded"),
            true,
        );
        let mut mesh_retry = super::ui_preparation_retry::UiPreparationRetry::default();
        mesh_retry.prepared();
        assert!(viewport.pending());
        assert!(!viewport.take_ready(false, true, false));
        assert!(viewport.pending());
        assert!(viewport.take_ready(true, true, false));
        assert!(!viewport.take_ready(true, true, false));
        assert_eq!(viewport.target, Some(math::Vec2::new(1710., 947.)));
        // Completion consumes just the wake, not the retained desired viewport.
        viewport.request(math::Vec2::new(1710., 896.));
        assert_eq!(viewport.target, Some(math::Vec2::new(1710., 896.)));
        viewport.retry.rejected(ResourceBudgetError::Busy, true);
        assert!(!viewport.take_ready(true, false, false));
        assert!(!viewport.pending());
    }

    #[test]
    fn web_dpr_changes_recompute_backing_from_css_without_resizing_logical_viewport() {
        let css = LogicalSize::new(1710.0, 952.0);
        for (scale, expected) in [
            (2.0, PhysicalSize::new(3420, 1904)),
            (1.25, PhysicalSize::new(2138, 1190)),
            (1.5, PhysicalSize::new(2565, 1428)),
            (1.0, PhysicalSize::new(1710, 952)),
            (2.0, PhysicalSize::new(3420, 1904)),
        ] {
            let physical = physical_size_for_css_size(css, scale);
            assert_eq!(physical, expected);
            let logical = physical.to_logical::<f64>(scale);
            assert!((logical.width - css.width).abs() <= 0.5 / scale + f64::EPSILON * css.width);
            assert!((logical.height - css.height).abs() <= 0.5 / scale + f64::EPSILON * css.height);
        }
    }

    #[test]
    fn web_css_size_conversion_rounds_fractional_pixels_and_keeps_a_nonzero_surface() {
        assert_eq!(
            physical_size_for_css_size(LogicalSize::new(100.5, 70.5), 1.25),
            PhysicalSize::new(126, 88)
        );
        assert_eq!(
            physical_size_for_css_size(LogicalSize::new(0.0, 0.0), 2.0),
            PhysicalSize::new(1, 1)
        );
    }

    #[test]
    fn idle_dirty_host_requests_one_frame_after_last_pause_reason_clears() {
        for pause_with_occlusion in [false, true] {
            let mut scheduler = FrameScheduler::default();
            scheduler.set_frame_policy(FramePolicy::Dirty);
            scheduler.set_continuous_redraw(false);
            let mut requested = 0;
            let transition = if pause_with_occlusion {
                scheduler.set_occluded(true)
            } else {
                scheduler.set_suspended(true)
            };
            assert!(!request_redraw_on_resume(transition, || requested += 1));
            assert!(!scheduler.is_active());
            assert_eq!(requested, 0);
            let transition = if pause_with_occlusion {
                scheduler.set_occluded(false)
            } else {
                scheduler.set_suspended(false)
            };
            assert!(request_redraw_on_resume(transition, || requested += 1));
            assert!(scheduler.is_active());
            assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
            assert_eq!(requested, 1, "Dirty mode cannot rely on a timed wakeup");
            assert!(!request_redraw_on_resume(ActivityTransition::None, || {
                requested += 1
            }));
            assert_eq!(requested, 1);
        }
    }

    #[test]
    fn resume_keeps_real_occlusion_until_both_pause_reasons_clear() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        scheduler.set_occluded(true);
        scheduler.set_suspended(true);
        let mut requested = 0;
        assert!(!request_redraw_on_resume(
            scheduler.set_suspended(false),
            || requested += 1
        ));
        assert!(!scheduler.is_active());
        assert_eq!(requested, 0);
        assert!(request_redraw_on_resume(
            scheduler.set_occluded(false),
            || requested += 1
        ));
        assert!(scheduler.is_active());
        assert_eq!(requested, 1);
    }

    #[test]
    fn startup_surface_occlusion_retries_without_fabricating_window_occlusion() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        retry_occluded_surface(&mut scheduler);
        assert!(scheduler.is_active());
        assert_eq!(scheduler.frame_policy(), FramePolicy::fixed(10));
        assert!(matches!(
            scheduler.control_flow(),
            ControlFlow::WaitUntil(_)
        ));
        scheduler.set_occluded(true);
        retry_occluded_surface(&mut scheduler);
        assert!(!scheduler.is_active());
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
        scheduler.set_occluded(false);
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn multi_window_control_flow_uses_the_most_eager_window() {
        let later = Instant::now() + std::time::Duration::from_secs(2);
        let earlier = Instant::now() + std::time::Duration::from_secs(1);
        assert_eq!(
            merge_control_flow(ControlFlow::Wait, ControlFlow::WaitUntil(later)),
            ControlFlow::WaitUntil(later)
        );
        assert_eq!(
            merge_control_flow(
                ControlFlow::WaitUntil(later),
                ControlFlow::WaitUntil(earlier)
            ),
            ControlFlow::WaitUntil(earlier)
        );
        assert_eq!(
            merge_control_flow(ControlFlow::Poll, ControlFlow::WaitUntil(earlier)),
            ControlFlow::Poll
        );
    }

    #[test]
    fn pending_gpu_retirement_wakes_without_enabling_idle_or_hidden_redraws() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        for hidden in [false, true] {
            scheduler.set_occluded(hidden);
            let now = Instant::now();
            assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
            assert_eq!(
                completion_control_flow(scheduler.control_flow(), true, now),
                ControlFlow::WaitUntil(now + std::time::Duration::from_millis(16))
            );
            assert!(!scheduler.continuous_redraw());
            assert_eq!(scheduler.frame_policy(), FramePolicy::Dirty);
            assert_eq!(
                completion_control_flow(scheduler.control_flow(), false, now),
                ControlFlow::Wait
            );
        }
    }

    #[test]
    fn completion_polls_preserve_earlier_frame_deadlines() {
        let now = Instant::now();
        let render_deadline = now + std::time::Duration::from_millis(3);
        assert_eq!(
            completion_control_flow(ControlFlow::WaitUntil(render_deadline), true, now),
            ControlFlow::WaitUntil(render_deadline)
        );
        assert_eq!(
            completion_control_flow(ControlFlow::Poll, true, now),
            ControlFlow::Poll
        );
    }

    #[test]
    fn max_policy_waits_during_submission_backpressure_and_recovers_after_retirement() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Max);
        let now = Instant::now();
        assert_eq!(
            native_frame_control_flow(&scheduler, true, true, now),
            ControlFlow::WaitUntil(now + std::time::Duration::from_millis(16))
        );
        assert_eq!(
            native_frame_control_flow(&scheduler, false, true, now),
            ControlFlow::Poll
        );
        assert_eq!(scheduler.frame_policy(), FramePolicy::Max);
    }

    #[test]
    fn window_spec_carries_optional_auxiliary_position() {
        let spec = WindowSpec::new("Aux", (800, 600)).with_position(120, 80);
        assert_eq!(spec.position, Some((120, 80)));
        assert_eq!(spec.initial_size, (800, 600));
    }

    #[test]
    fn window_spec_effective_app_name_falls_back_cleanly() {
        let explicit = WindowSpec::new("Editor", (800, 600)).with_app_name("Custom Studio");
        assert_eq!(explicit.effective_app_name(), "Custom Studio");

        let from_title = WindowSpec::new("My Workbench", (800, 600));
        assert_eq!(from_title.effective_app_name(), "My Workbench");

        let blank_explicit = WindowSpec::new("My Workbench", (800, 600)).with_app_name("   ");
        assert_eq!(blank_explicit.effective_app_name(), "My Workbench");

        let fallback = WindowSpec::new("   ", (800, 600));
        assert_eq!(fallback.effective_app_name(), "Cell Workbench");
    }

    #[test]
    fn window_spec_opts_into_title_bar_overlay() {
        let system = WindowSpec::new("System", (800, 600));
        let overlay = WindowSpec::new("Overlay", (800, 600)).with_title_bar_overlay();

        assert_eq!(system.title_bar_style, WindowTitleBarStyle::System);
        assert_eq!(overlay.title_bar_style, WindowTitleBarStyle::Overlay);
        assert_eq!(
            overlay.title_bar_style_for(PlatformCapabilities::for_platform(PlatformKind::MacOs)),
            WindowTitleBarStyle::Overlay
        );
        assert_eq!(
            overlay.title_bar_style_for(PlatformCapabilities::for_platform(PlatformKind::Windows)),
            WindowTitleBarStyle::System
        );
        assert_eq!(
            overlay.title_bar_style_for(PlatformCapabilities::for_platform(PlatformKind::Web)),
            WindowTitleBarStyle::System
        );
    }

    #[test]
    fn auxiliary_destruction_keeps_application_menu_and_refresh_live() {
        struct MenuOwner(std::rc::Rc<std::cell::Cell<usize>>);
        impl Drop for MenuOwner {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let drops = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut menu = Some(MenuOwner(drops.clone()));
        let mut retired = false;
        retire_native_menu(
            &mut menu,
            &mut retired,
            NativeMenuExitEvent::WindowDestroyed { primary: false },
        );
        let mut refreshes = 0;
        with_live_native_menu(retired, || refreshes += 1);
        assert_eq!(refreshes, 1);
        assert!(menu.is_some());
        assert_eq!(drops.get(), 0);
    }

    #[test]
    fn primary_destruction_retires_menu_before_late_refreshes() {
        struct MenuOwner(std::rc::Rc<std::cell::Cell<usize>>);
        impl Drop for MenuOwner {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let drops = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut menu = Some(MenuOwner(drops.clone()));
        let mut retired = false;
        retire_native_menu(
            &mut menu,
            &mut retired,
            NativeMenuExitEvent::WindowDestroyed { primary: true },
        );
        assert_eq!(drops.get(), 1);
        with_live_native_menu(retired, || panic!("late Resumed must not install a menu"));
        with_live_native_menu(retired, || {
            panic!("late AboutToWait must not refresh a menu")
        });
        retire_native_menu(&mut menu, &mut retired, NativeMenuExitEvent::LoopExiting);
        assert_eq!(drops.get(), 1);
    }

    #[test]
    fn loop_exit_without_installed_menu_still_blocks_late_installation() {
        let mut menu: Option<()> = None;
        let mut retired = false;
        retire_native_menu(&mut menu, &mut retired, NativeMenuExitEvent::LoopExiting);
        with_live_native_menu(retired, || {
            panic!("exit before Resumed cannot later install a menu")
        });
        retire_native_menu(
            &mut menu,
            &mut retired,
            NativeMenuExitEvent::WindowDestroyed { primary: true },
        );
        with_live_native_menu(retired, || {
            panic!("Destroyed after LoopExiting must stay retired")
        });
    }

    #[test]
    fn native_menu_item_carries_dynamic_state_and_accelerator() {
        let item = NativeMenuItem::new("edit.undo", "Undo")
            .with_enabled(false)
            .with_accelerator("CmdOrCtrl+Z");
        assert!(!item.enabled);
        assert_eq!(item.accelerator.as_deref(), Some("CmdOrCtrl+Z"));
    }

    #[test]
    fn overlay_title_bar_recognizes_double_click_without_claiming_client_content() {
        let mut interaction = OverlayTitleBarInteraction::new(WindowTitleBarStyle::Overlay);
        let now = Instant::now();
        let position = Vec2::new(160.0, 16.0);

        assert_eq!(
            interaction.register_click(position, now, true),
            Some(OverlayTitleBarAction::BeginDrag)
        );
        assert_eq!(
            interaction.register_click(
                position + Vec2::new(2.0, 1.0),
                now + std::time::Duration::from_millis(200),
                true,
            ),
            Some(OverlayTitleBarAction::ToggleMaximize)
        );
        assert_eq!(
            interaction.register_click(
                position,
                now + std::time::Duration::from_millis(250),
                false,
            ),
            None
        );
        assert!(!interaction.consume_left_release);
    }
}

#[cfg(test)]
mod web_gpu_startup_tests {
    use super::WebGpuStartup;

    #[test]
    fn readiness_requires_one_validated_frame() {
        let mut state = WebGpuStartup::default();
        assert!(!state.complete_frame(true));
        assert!(state.begin_frame());
        assert!(!state.begin_frame());
        assert!(state.complete_frame(true));
        assert_eq!(state, WebGpuStartup::Ready);
        assert!(!state.begin_frame());
        assert!(!state.complete_frame(true));
    }

    #[test]
    fn asynchronous_error_cannot_be_overwritten_by_late_success() {
        for initial in [WebGpuStartup::Validating, WebGpuStartup::Ready] {
            let mut state = initial;
            assert!(!state.complete_frame(false));
            assert_eq!(state, WebGpuStartup::Failed);
            assert!(!state.complete_frame(true));
            assert!(!state.begin_frame());
            assert_eq!(state, WebGpuStartup::Failed);
        }
    }
}

#[cfg(test)]
mod application_work_tests;

fn route_accessibility_actions(
    app: &mut impl EuiApplication,
    requests: Vec<eui::SemanticsActionRequest>,
    event_count: usize,
) {
    for request in requests {
        app.perform_accessibility_action_after_input(request, event_count);
    }
}

#[cfg(test)]
mod embedded_accessibility_tests {
    use super::*;
    struct Embedded {
        status: UiRuntime,
        running: UiRuntime,
    }
    impl EuiApplication for Embedded {
        fn init() -> Self {
            Self {
                status: UiRuntime::new(eui::UiScene::new(eui::Label::new("Launcher"))),
                running: UiRuntime::new(eui::UiScene::new(eui::Button::new(
                    "Actual project action",
                ))),
            }
        }
        fn runtime(&self) -> &UiRuntime {
            &self.status
        }
        fn runtime_mut(&mut self) -> &mut UiRuntime {
            &mut self.status
        }
        fn accessibility_tree(&self) -> Option<eui::SemanticsNode> {
            self.running.scene().semantics_tree()
        }
        fn perform_accessibility_action_after_input(
            &mut self,
            request: eui::SemanticsActionRequest,
            event_count: usize,
        ) {
            self.running
                .perform_semantics_action_after_input(request, event_count);
        }
        fn process_frame(&mut self, frame: UiFrame, _: Vec2) -> FrameOutput {
            FrameOutput::new(frame.mesh, frame.mesh_changed)
        }
    }
    #[test]
    fn embedded_accessibility_routes_real_actions_without_touching_status_runtime() {
        let mut app = Embedded::init();
        app.running.update(Vec2::new(320., 100.));
        let target = app.running.scene().root().id();
        assert!(app.accessibility_tree().unwrap().find(target).is_some());
        assert_ne!(target, app.runtime().scene().root().id());
        route_accessibility_actions(
            &mut app,
            vec![eui::SemanticsActionRequest {
                target,
                action: eui::SemanticsAction::Activate,
            }],
            0,
        );
        assert!(!app.status.has_pending_input_transactions());
        assert!(app.running.has_pending_input_transactions());
        let frame = app.running.update(Vec2::new(320., 100.));
        assert!(frame.actions.iter().any(|action| action.source == target));
        assert!(!app.status.has_pending_input_transactions());
    }
}
