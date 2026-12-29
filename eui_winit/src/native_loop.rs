//! Native desktop winit event loop for single-window and multi-window EUI applications.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::{collections::HashMap, time::Instant};

use render::{ActivityTransition, FramePolicy, FrameScheduler};
#[cfg(not(target_arch = "wasm32"))]
use render::{SurfaceErrorAction, surface_error_action};
#[cfg(target_os = "macos")]
use render::frame_time_seconds;
#[cfg(all(not(target_arch = "wasm32"), target_os = "macos"))]
use winit::platform::macos::{EventLoopBuilderExtMacOS, WindowAttributesExtMacOS};
use winit::{event::WindowEvent, window::Window};
#[cfg(not(target_arch = "wasm32"))]
use winit::{dpi::{LogicalPosition, LogicalSize}, window::WindowAttributes};
#[cfg(not(target_arch = "wasm32"))]
use winit::{
    event::Event,
    event_loop::{ControlFlow, EventLoop},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::app::{
    EuiApplication, HostUserEvent, HostWindowId, MultiWindowEuiApplication, PendingApplicationWork,
    WindowSpec, application_waker, application_work_requires_frame,
    deferred_application_work_flow,
};
#[cfg(target_os = "macos")]
use crate::app::WindowTitleBarStyle;
#[cfg(not(target_arch = "wasm32"))]
use crate::host_state::{HostRenderError, HostState};
#[cfg(target_os = "macos")]
use crate::macos_scrub_cursor;
#[cfg(not(target_arch = "wasm32"))]
use crate::native_menu::install_native_menu_event_handler;
#[cfg(target_os = "macos")]
use crate::native_menu::{
    NativeMenuExitEvent, install_macos_menu, retire_native_menu, with_live_native_menu,
};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn desktop_window_attributes(spec: &WindowSpec) -> WindowAttributes {
    let mut attributes = WindowAttributes::default()
        .with_title(&spec.title)
        .with_window_icon(spec.window_icon.clone())
        .with_inner_size(LogicalSize::new(spec.initial_size.0, spec.initial_size.1))
        .with_min_inner_size(LogicalSize::new(spec.min_size.0, spec.min_size.1));
    // AccessKit (`accesskit_winit`) must attach to the window before its first visibility/focus.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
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
pub(crate) fn retry_occluded_surface(scheduler: &mut FrameScheduler) {
    scheduler.set_frame_policy(FramePolicy::fixed(10));
    scheduler.set_continuous_redraw(true);
}

/// A resumed dirty host needs one redraw even when no animation is active.
/// Keep the scheduler's real occlusion/suspension state as the authority.
pub(crate) fn request_redraw_on_resume(transition: ActivityTransition, request_redraw: impl FnOnce()) -> bool {
    if transition != ActivityTransition::Resumed {
        return false;
    }
    request_redraw();
    log::debug!(target: "cell_host_trace", "activity resumed: requested one redraw");
    true
}

pub(crate) fn trace_window_event(window: &Window, event: &WindowEvent, scheduler: &FrameScheduler) {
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
pub(crate) fn desktop_event_loop_builder() -> winit::event_loop::EventLoopBuilder<HostUserEvent> {
    #[allow(unused_mut)]
    let mut builder = EventLoop::<HostUserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    builder.with_activate_ignoring_other_apps(crate::perf_trace::autoplay_enabled());
    builder
}

/// Launch an EUI application in the shared native winit/wgpu host.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_app<U: EuiApplication>(spec: WindowSpec) -> anyhow::Result<()> {
    crate::perf_trace::mark_process_start();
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
    let host_waker = application_waker(accessibility_proxy.clone(), window.id());
    state.app.set_host_waker(host_waker.clone());
    let devtools = match crate::devtools_host::DevToolsTransport::start(
        &crate::devtools_host::DevToolsConfig::from_env(),
        host_waker,
    ) {
        Ok(transport) => transport,
        Err(error) => {
            log::error!("failed to start EUI DevTools transport: {error}");
            None
        }
    };
    if let Some(theme) = window.theme() {
        let _ = state.app.on_system_theme_changed(map_winit_theme(theme));
    }
    let mut last_system_reduced_motion = crate::system_prefers_reduced_motion();
    let _ = state
        .app
        .on_system_reduced_motion_changed(last_system_reduced_motion);
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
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
                WindowEvent::ThemeChanged(theme) => {
                    if state.app.on_system_theme_changed(map_winit_theme(theme)) {
                        window.request_redraw();
                    }
                }
                WindowEvent::Focused(true) => {
                    let reduced_motion = crate::system_prefers_reduced_motion();
                    if reduced_motion != last_system_reduced_motion {
                        last_system_reduced_motion = reduced_motion;
                        if state.app.on_system_reduced_motion_changed(reduced_motion) {
                            window.request_redraw();
                        }
                    }
                }
                WindowEvent::RedrawRequested => {
                    if scheduler.is_active() {
                        if crate::perf_trace::autoplay_enabled() && state.step_perf_autoplay() {
                            crate::perf_trace::finish_and_write();
                            target.exit();
                            return;
                        }
                        state.begin_native_redraw();
                        state.advance_frame();
                    }
                    if scheduler.is_active() {
                        render_native_window(&mut state, &mut scheduler);
                        if crate::perf_trace::autoplay_enabled() {
                            if crate::perf_trace::autoplay_finished() {
                                crate::perf_trace::finish_and_write();
                                target.exit();
                                return;
                            }
                            window.request_redraw();
                        }
                    } else {
                        state.render_screenshot_offscreen();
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
            if let Some(focused) = state.publish_startup_visibility(target) {
                scheduler.handle_window_event(&WindowEvent::Focused(focused));
                if crate::perf_trace::autoplay_enabled() {
                    window.focus_window();
                }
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
            } else if state.ui_font_preparation.dispatch_menu(|| {
                state.app.handle_native_menu_command(&command)
            }) {
                window.request_redraw();
            }
        }
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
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
            if let Some(transport) = &devtools
                && transport.drain(&mut state.app, state.logical_size)
            {
                window.request_redraw();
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
            // Service pending automation screenshots via offscreen render in all window states
            // (including active-but-unfocused/other-Space macOS windows where Cocoa may defer
            // RedrawRequested or swapchain acquire). No-op when no screenshot is queued.
            state.render_screenshot_offscreen();
            let frame_flow = state.poll_and_schedule_native_frame(&mut scheduler, &accessibility_proxy);
            let redraw = state.service_native_cursor_redraw(scheduler.is_active());
            let mut flow = merge_control_flow(redraw, frame_flow);
            if state.input.has_pending_touch_long_press() {
                window.request_redraw();
                flow = merge_control_flow(
                    flow,
                    ControlFlow::WaitUntil(Instant::now() + std::time::Duration::from_millis(32)),
                );
            }
            target.set_control_flow(application_work.preserve_queued_turn(flow));
        }
        Event::LoopExiting => {
            crate::perf_trace::finish_and_write();
            #[cfg(target_os = "macos")]
            retire_native_menu(
                &mut native_menu,
                &mut native_menu_retired,
                NativeMenuExitEvent::LoopExiting,
            );
        }
        _ => {}
    })?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
struct DesktopWindowHost<U: MultiWindowEuiApplication> {
    host_id: HostWindowId,
    state: HostState<'static, U>,
    scheduler: FrameScheduler,
    last_system_reduced_motion: bool,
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
    let host_waker = application_waker(accessibility_proxy.clone(), window.id());
    state.app.set_host_waker(host_waker);
    if let Some(theme) = window.theme() {
        let _ = state.app.on_system_theme_changed(map_winit_theme(theme));
    }
    let initial_system_reduced_motion = crate::system_prefers_reduced_motion();
    let _ = state
        .app
        .on_system_reduced_motion_changed(initial_system_reduced_motion);
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    state
        .accessibility
        .set_event_loop_proxy(accessibility_proxy.clone());
    let mut windows = HashMap::from([(
        primary_window,
        DesktopWindowHost {
            host_id: HostWindowId::PRIMARY,
            state,
            scheduler: FrameScheduler::default(),
            last_system_reduced_motion: initial_system_reduced_motion,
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
                    WindowEvent::ThemeChanged(theme) => {
                        if host.state.app.on_system_theme_changed(map_winit_theme(theme)) {
                            host.state.window.request_redraw();
                        }
                    }
                    WindowEvent::Focused(true) => {
                        let reduced_motion = crate::system_prefers_reduced_motion();
                        if reduced_motion != host.last_system_reduced_motion {
                            host.last_system_reduced_motion = reduced_motion;
                            if host
                                .state
                                .app
                                .on_system_reduced_motion_changed(reduced_motion)
                            {
                                host.state.window.request_redraw();
                            }
                        }
                    }
                    WindowEvent::RedrawRequested => {
                        if host.scheduler.is_active() {
                            host.state.begin_native_redraw();
                            host.state.advance_frame();
                        }
                        if host.scheduler.is_active() {
                            render_native_window(&mut host.state, &mut host.scheduler);
                            requests = host.state.app.take_auxiliary_window_requests();
                            close_auxiliary = window_id != primary_window
                                && host.state.app.window_close_requested();
                        } else {
                            host.state.render_screenshot_offscreen();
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
                        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
                        state
                            .accessibility
                            .set_event_loop_proxy(accessibility_proxy.clone());
                        let mut scheduler = FrameScheduler::default();
                        if let Some(focused) = state.publish_startup_visibility(target) {
                            scheduler.handle_window_event(&WindowEvent::Focused(focused));
                        }
                        window.request_redraw();
                        let aux_system_reduced_motion = crate::system_prefers_reduced_motion();
                        let _ = state
                            .app
                            .on_system_reduced_motion_changed(aux_system_reduced_motion);
                        windows.insert(
                            window_id,
                            DesktopWindowHost {
                                host_id,
                                state,
                                scheduler,
                                last_system_reduced_motion: aux_system_reduced_motion,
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
                if let Some(focused) = host.state.publish_startup_visibility(target) {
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
                && primary.state.ui_font_preparation.dispatch_menu(|| {
                    primary.state.app.handle_native_menu_command(&command)
                })
            {
                primary.state.window.request_redraw();
            }
        }
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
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
                // Service pending automation screenshots via offscreen render in all window states
                // so macOS background/other-Space windows never time out waiting for RedrawRequested.
                host.state.render_screenshot_offscreen();
                control_flow = merge_control_flow(
                    control_flow,
                    host.state.poll_and_schedule_native_frame(&mut host.scheduler, &accessibility_proxy),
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

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn merge_control_flow(left: ControlFlow, right: ControlFlow) -> ControlFlow {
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
pub(crate) fn completion_control_flow(flow: ControlFlow, pending: bool, now: Instant) -> ControlFlow {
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
pub(crate) fn native_frame_control_flow(
    scheduler: &FrameScheduler,
    submission_deferred: bool,
    pending: bool,
    now: Instant,
) -> ControlFlow {
    // Only foreground backpressure needs low-latency retirement. Keep the
    // ordinary poll cadence for idle work, readbacks and hidden windows.
    if submission_deferred && pending && scheduler.is_active() && scheduler.is_focused() {
        return ControlFlow::WaitUntil(now + std::time::Duration::from_millis(1));
    }
    let drawing = if submission_deferred {
        ControlFlow::Wait
    } else {
        scheduler.control_flow()
    };
    completion_control_flow(drawing, pending, now)
}

#[cfg(not(target_arch = "wasm32"))]
fn render_native_window<U: EuiApplication>(
    state: &mut HostState<'_, U>,
    scheduler: &mut FrameScheduler,
) {
    match state.render() {
        Ok(_) => {
            scheduler.set_frame_policy(state.app.frame_policy());
            scheduler.set_continuous_redraw(state.animations_active);
        }
        Err(HostRenderError::Font) => {
            crate::perf_trace::record_skipped_frame("font_not_ready");
            scheduler.set_frame_policy(FramePolicy::Dirty);
            scheduler.set_continuous_redraw(false);
        }
        Err(HostRenderError::SurfaceRepaint) => {
            crate::perf_trace::record_skipped_frame("surface_repaint");
        }
        Err(HostRenderError::Resources(error)) => {
            if crate::perf_trace::config().is_some() {
                crate::perf_trace::record_skipped_frame(format!("resources:{error}"));
            }
            state.log_native_gpu_submission_error(error);
        }
        Err(HostRenderError::Surface(error)) => {
            if crate::perf_trace::config().is_some() {
                crate::perf_trace::record_skipped_frame(format!("surface:{error:?}"));
            }
            match surface_error_action(&error) {
                SurfaceErrorAction::Reconfigure => {
                    state.reconfigure_surface();
                    retry_occluded_surface(scheduler);
                }
                SurfaceErrorAction::SkipFrame => {}
                SurfaceErrorAction::PauseUntilVisible => retry_occluded_surface(scheduler),
                SurfaceErrorAction::Report => {
                    log::error!("render error: {error:?}");
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn map_winit_theme(theme: winit::window::Theme) -> eui::ThemeMode {
    match theme {
        winit::window::Theme::Light => eui::ThemeMode::Light,
        winit::window::Theme::Dark => eui::ThemeMode::Dark,
    }
}
