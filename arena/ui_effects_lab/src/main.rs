//! Native 窗口版：键盘调参（审阅点①选 c）。
//! 1-8 切特效 / 空格触发 / R 复位 / T 明暗 / C 卡面切换
//! Tab 或 Q/E 选参数，- = 调参，, . 拖进度，Esc 退出。

use std::{sync::Arc, time::Instant};

use ui_effects_lab::{
    render::{Renderer, request_device},
    sim::{Effect, State},
};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};

struct App {
    window: Option<Arc<Window>>,
    surface: Option<wgpu::Surface<'static>>,
    device: Option<wgpu::Device>,
    queue: Option<wgpu::Queue>,
    config: Option<wgpu::SurfaceConfiguration>,
    renderer: Option<Renderer>,
    state: State,
    cursor: [f32; 2],
    last: Instant,
    title_dirty: bool,
}

impl App {
    fn new() -> Self {
        Self {
            window: None,
            surface: None,
            device: None,
            queue: None,
            config: None,
            renderer: None,
            state: State::new(1280.0, 800.0),
            cursor: [0.0; 2],
            last: Instant::now(),
            title_dirty: true,
        }
    }

    fn update_title(&mut self) {
        if !self.title_dirty {
            return;
        }
        self.title_dirty = false;
        if let Some(w) = &self.window {
            let s = &self.state;
            let defs = s.effect.params();
            let (pname, pval) = defs
                .get(s.selected_param)
                .map(|d| (d.0, s.params[s.selected_param]))
                .unwrap_or(("-", 0.0));
            w.set_title(&format!(
                "UI 特效实验室 | {} | {} | 参数 {}={:.2} (Tab选 -/=调) 空格触发 R复位 T主题 C卡面",
                s.effect.name(),
                s.effect.hint(),
                pname,
                pval
            ));
        }
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        self.state.update(dt);
        self.update_title();
        let (Some(surface), Some(device), Some(queue), Some(config), Some(renderer)) = (
            &self.surface,
            &self.device,
            &self.queue,
            &self.config,
            &self.renderer,
        ) else {
            return;
        };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(device, config);
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        renderer.render(
            device,
            queue,
            &view,
            &self.state,
            config.width,
            config.height,
        );
        if let Some(w) = &self.window {
            w.pre_present_notify();
        }
        queue.present(frame);
    }

    fn key(&mut self, key: &Key, event_loop: &ActiveEventLoop) {
        self.title_dirty = true;
        match key {
            Key::Named(NamedKey::Escape) => event_loop.exit(),
            Key::Named(NamedKey::Space) => self.state.trigger(),
            Key::Named(NamedKey::Tab) => {
                let n = self.state.effect.params().len();
                self.state.selected_param = (self.state.selected_param + 1) % n;
            }
            Key::Character(c) => match c.as_str() {
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" => {
                    let i = c.parse::<usize>().unwrap() - 1;
                    self.state.switch(Effect::from_index(i));
                }
                "r" | "R" => self.state.reset(),
                "t" | "T" => self.state.dark = !self.state.dark,
                "c" | "C" => self.state.art = if self.state.art > 0.5 { 0.0 } else { 1.0 },
                "q" | "Q" => {
                    let n = self.state.effect.params().len();
                    self.state.selected_param = (self.state.selected_param + n - 1) % n;
                }
                "e" | "E" => {
                    let n = self.state.effect.params().len();
                    self.state.selected_param = (self.state.selected_param + 1) % n;
                }
                "-" | "_" => self.state.adjust_param(-1.0),
                "=" | "+" => self.state.adjust_param(1.0),
                "," => self.state.scrub(-0.03),
                "." => self.state.scrub(0.03),
                _ => {}
            },
            _ => {}
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("UI 特效实验室")
            .with_inner_size(LogicalSize::new(1280.0, 800.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window.clone()).expect("surface");
        let (_, adapter, device, queue) = pollster::block_on(request_device(Some(&surface)));
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            color_space: wgpu::SurfaceColorSpace::Auto,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);
        self.renderer = Some(Renderer::new(&device, format));
        self.state.layout(config.width as f32, config.height as f32);
        self.state.reset();
        self.window = Some(window);
        self.surface = Some(surface);
        self.device = Some(device);
        self.queue = Some(queue);
        self.config = Some(config);
        self.last = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    return;
                }
                if let (Some(surface), Some(device), Some(config)) =
                    (&self.surface, &self.device, &mut self.config)
                {
                    config.width = size.width;
                    config.height = size.height;
                    surface.configure(device, config);
                }
                self.state.layout(size.width as f32, size.height as f32);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = [position.x as f32, position.y as f32];
                self.state.pointer_move(self.cursor);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                // 左侧栏点击切特效
                let p = self.cursor;
                let h = self
                    .config
                    .as_ref()
                    .map(|c| c.height as f32)
                    .unwrap_or(800.0);
                if p[0] < 176.0 {
                    for i in 0..8 {
                        let cy = 86.0 + i as f32 * ((h - 150.0) / 7.0);
                        if (p[1] - cy).abs() < 30.0 {
                            self.state.switch(Effect::from_index(i));
                            self.title_dirty = true;
                            return;
                        }
                    }
                }
                self.state.pointer_down(p);
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.state.pointer_up(self.cursor),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                self.key(&event.logical_key, event_loop);
            }
            WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run app");
}
