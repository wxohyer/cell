//! Native presentation for a matched CPU stress comparison. It steps at most
//! one logical tick per redraw, never tries to catch up after a slow sample.
use cloth_lab::{
    clock::STEP,
    stress::{StressComparison, StressConfig},
    view::View,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

struct StressWindow {
    model: StressComparison,
    window: Option<Arc<Window>>,
    view: Option<View>,
    paused: bool,
    occluded: bool,
    minimized: bool,
    single_step: bool,
    redraw: bool,
    next: Instant,
    title: Instant,
    frames: usize,
    limit: Option<usize>,
    error: Option<String>,
}

impl StressWindow {
    fn title(&mut self, now: Instant) {
        self.title = now;
        let Some(window) = &self.window else {
            return;
        };
        let t = self.model.timing();
        let status = if self.paused { "暂停" } else { "运行" };
        let cost = if t.samples == 0 {
            String::new()
        } else {
            format!(" · CPU p95 {:.2}/{:.2} ms", t.serial_p95_ms, t.pool_p95_ms)
        };
        window.set_title(&format!(
            "Cloth Lab · CPU 压力对照 | 左 1 线程 / 右 {} 线程 · 每边 {} 组 · #{} {status}{cost} | I 组数 · W 线程 · Space 暂停 · N 单步 · R 重播",
            self.model.workers(), self.model.config().instances, self.model.ticks()
        ));
    }

    fn key(&mut self, key: KeyCode, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let mut config = self.model.config();
        let restart = match key {
            KeyCode::Escape => {
                event_loop.exit();
                return Ok(());
            }
            KeyCode::Space => {
                self.paused = !self.paused;
                self.single_step = false;
                false
            }
            KeyCode::KeyN if self.paused => {
                self.single_step = true;
                false
            }
            KeyCode::KeyR => true,
            KeyCode::KeyI => {
                config.instances = match config.instances {
                    1 => 4,
                    4 => 16,
                    _ => 1,
                };
                true
            }
            KeyCode::KeyW => {
                config.workers = match config.workers {
                    1 => 2,
                    2 => 4,
                    4 => 8,
                    _ => 1,
                };
                true
            }
            _ => return Ok(()),
        };
        if restart {
            self.model = StressComparison::new(config)?;
            self.single_step = false;
        }
        let now = Instant::now();
        self.next = now;
        self.redraw = true;
        self.title(now);
        Ok(())
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let start = Instant::now();
        self.redraw = false;
        if (self.paused && std::mem::take(&mut self.single_step))
            || (!self.paused && start >= self.next)
        {
            self.model.step()?;
            self.next = start + STEP;
        }
        if let Some(view) = &mut self.view {
            if view.draw_stress(&self.model)? {
                self.frames += 1;
            } else if self.paused {
                // A discarded swapchain image is not a benchmark sample or
                // a reason to advance the shared tick again.
                self.redraw = true;
                self.next = start + STEP;
            }
        }
        if start.saturating_duration_since(self.title) > Duration::from_millis(350) || self.paused {
            self.title(start);
        }
        if self.limit.is_some_and(|n| self.frames >= n) {
            println!(
                "stress_window frames={} ticks={}",
                self.frames,
                self.model.ticks()
            );
            self.model.print_summary();
            event_loop.exit();
        }
        Ok(())
    }

    fn event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) -> Result<(), String> {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if !occluded {
                    self.redraw = true;
                    self.next = Instant::now();
                }
            }
            WindowEvent::Resized(size) => {
                self.minimized = size.width == 0 || size.height == 0;
                if let Some(view) = &mut self.view {
                    view.resize(size);
                }
                self.redraw = true;
                self.next = Instant::now();
            }
            WindowEvent::RedrawRequested if !self.occluded && !self.minimized => {
                self.frame(event_loop)?
            }
            WindowEvent::KeyboardInput { event, .. }
                if !event.repeat && event.state == ElementState::Pressed =>
            {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key(code, event_loop)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl ApplicationHandler for StressWindow {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        match event_loop
            .create_window(
                Window::default_attributes()
                    .with_title("Cloth Lab · CPU stress")
                    .with_inner_size(LogicalSize::new(1120., 720.))
                    .with_min_inner_size(LogicalSize::new(640., 480.)),
            )
            .map_err(|e| e.to_string())
            .map(Arc::new)
            .and_then(|window| {
                pollster::block_on(View::new(window.clone())).map(|view| (window, view))
            }) {
            Ok((window, view)) => {
                self.window = Some(window);
                self.view = Some(view);
                self.occluded = false;
                self.minimized = false;
                let now = Instant::now();
                self.next = now;
                self.redraw = true;
                self.title(now);
            }
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.view = None;
        self.window = None;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_some_and(|w| w.id() == id) {
            if let Err(error) = self.event(event_loop, event) {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = &self.window else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        if self.occluded || self.minimized {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        let now = Instant::now();
        if (self.redraw || !self.paused) && now >= self.next {
            window.request_redraw();
        }
        if !self.redraw && self.paused {
            event_loop.set_control_flow(ControlFlow::Wait);
        } else if now < self.next {
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.next));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

pub(super) fn run(config: StressConfig, limit: Option<usize>) -> Result<(), String> {
    let now = Instant::now();
    let mut app = StressWindow {
        model: StressComparison::new(config)?,
        window: None,
        view: None,
        paused: false,
        occluded: false,
        minimized: false,
        single_step: false,
        redraw: true,
        next: now,
        title: now,
        frames: 0,
        limit,
        error: None,
    };
    EventLoop::new()
        .map_err(|e| e.to_string())?
        .run_app(&mut app)
        .map_err(|e| e.to_string())?;
    app.error.map_or(Ok(()), Err)
}
