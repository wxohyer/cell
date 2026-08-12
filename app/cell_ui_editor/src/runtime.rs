use std::sync::Arc;

use anyhow::Result;
use math::Vec2;
use render::{
    UiMeshRenderer,
    core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface},
};
use wgpu::{Color, CurrentSurfaceTexture};
use winit::{
    dpi::{LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, WindowEvent},
    keyboard::{Key, NamedKey},
    window::Window,
};

use crate::ui::UiEditor;

pub fn run() -> Result<()> {
    desktop::run()
}

struct State<'a> {
    window: Arc<Window>,
    bootstrap: RenderBootstrap<'a>,
    renderer: UiMeshRenderer,
    ui: UiEditor,
    physical_size: PhysicalSize<u32>,
    logical_size: Vec2,
    command_down: bool,
    shift_down: bool,
}

impl<'a> State<'a> {
    async fn new(window: Arc<Window>) -> Result<Self, BootstrapError> {
        let bootstrap = initialize(Arc::clone(&window)).await?;
        let scale = window.scale_factor() as f32;
        let logical_size = Vec2::new(
            bootstrap.config.width as f32 / scale,
            bootstrap.config.height as f32 / scale,
        );
        let physical_size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        let mut renderer = UiMeshRenderer::new(&bootstrap.context);
        renderer.update_viewport(
            &bootstrap.context,
            logical_size.x.round() as u32,
            logical_size.y.round() as u32,
        );
        let mut state = Self {
            window,
            bootstrap,
            renderer,
            ui: UiEditor::new(),
            physical_size,
            logical_size,
            command_down: false,
            shift_down: false,
        };
        state.update_gpu_state();
        Ok(state)
    }

    fn handle_window_event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self.window.scale_factor() as f32;
                self.ui.pointer_moved(
                    Vec2::new(position.x as f32 / scale, position.y as f32 / scale),
                    self.logical_size,
                );
            }
            WindowEvent::CursorLeft { .. } => self.ui.pointer_left(),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => self.ui.primary_pressed(self.logical_size),
                ElementState::Released => self.ui.primary_released(self.logical_size),
            },
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => self.ui.insert_text(text),
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                self.command_down = state.super_key() || state.control_key();
                self.shift_down = state.shift_key();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) => self.ui.commit_edit(),
                    Key::Named(NamedKey::Escape) => self.ui.cancel_edit(),
                    Key::Named(NamedKey::Backspace) => self.ui.backspace(),
                    Key::Named(NamedKey::Delete) => self.ui.delete_selected(),
                    Key::Character(value)
                        if self.command_down && value.eq_ignore_ascii_case("s") =>
                    {
                        self.ui.save()
                    }
                    Key::Character(value)
                        if self.command_down
                            && value.eq_ignore_ascii_case("z")
                            && self.shift_down =>
                    {
                        self.ui.redo()
                    }
                    Key::Character(value)
                        if self.command_down && value.eq_ignore_ascii_case("z") =>
                    {
                        self.ui.undo()
                    }
                    Key::Character(value)
                        if self.command_down && value.eq_ignore_ascii_case("d") =>
                    {
                        self.ui.duplicate_selected()
                    }
                    Key::Character(value)
                        if self.command_down && value.eq_ignore_ascii_case("a") =>
                    {
                        self.ui.select_all_edit()
                    }
                    _ => {
                        if !self.command_down
                            && let Some(text) = &event.text
                        {
                            self.ui.insert_text(text);
                        }
                    }
                }
            }
            WindowEvent::Focused(false) => {
                self.command_down = false;
                self.shift_down = false;
            }
            _ => {}
        }
    }

    fn update_gpu_state(&mut self) {
        let mesh = self.ui.build_mesh(self.logical_size);
        self.renderer
            .update_font_atlas(&self.bootstrap.context, &self.ui.font_atlas());
        self.renderer
            .update_image_atlas(&self.bootstrap.context, &self.ui.image_atlas());
        self.renderer.upload_mesh(&self.bootstrap.context, &mesh);
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if let Some(config) = resize_surface(&mut self.bootstrap, size) {
            self.physical_size = size;
            let scale = self.window.scale_factor() as f32;
            self.logical_size =
                Vec2::new(config.width as f32 / scale, config.height as f32 / scale);
            self.renderer.update_viewport(
                &self.bootstrap.context,
                self.logical_size.x.round() as u32,
                self.logical_size.y.round() as u32,
            );
        }
    }

    fn render(&self) -> Result<(), CurrentSurfaceTexture> {
        self.renderer.render_to_surface(
            &self.bootstrap.context,
            Color {
                r: 0.035,
                g: 0.041,
                b: 0.052,
                a: 1.0,
            },
        )
    }
}

fn handle_surface_error(state: &mut State<'_>, error: CurrentSurfaceTexture) {
    match error {
        CurrentSurfaceTexture::Lost | CurrentSurfaceTexture::Outdated => {
            state.resize(state.physical_size)
        }
        CurrentSurfaceTexture::Timeout
        | CurrentSurfaceTexture::Occluded
        | CurrentSurfaceTexture::Validation => {}
        CurrentSurfaceTexture::Success(_) | CurrentSurfaceTexture::Suboptimal(_) => unreachable!(),
    }
}

mod desktop {
    use super::*;
    use winit::{
        event::Event,
        event_loop::{ControlFlow, EventLoop},
        window::WindowAttributes,
    };

    pub fn run() -> Result<()> {
        env_logger::init();
        log::info!("starting Cell UI Editor");
        let event_loop = EventLoop::new()?;
        let attributes = WindowAttributes::default()
            .with_title("Cell UI Editor")
            .with_inner_size(LogicalSize::new(1440.0, 860.0))
            .with_min_inner_size(LogicalSize::new(1100.0, 720.0));
        #[allow(deprecated)]
        let window = Arc::new(event_loop.create_window(attributes)?);
        window.set_ime_allowed(true);
        let mut state = pollster::block_on(State::new(Arc::clone(&window)))?;
        #[allow(deprecated)]
        event_loop.run(move |event, target| {
            target.set_control_flow(ControlFlow::Poll);
            match event {
                Event::WindowEvent { event, window_id } if window_id == window.id() => {
                    state.handle_window_event(&event);
                    match event {
                        WindowEvent::CloseRequested => target.exit(),
                        WindowEvent::Resized(size) => state.resize(size),
                        WindowEvent::ScaleFactorChanged { .. } => state.resize(window.inner_size()),
                        WindowEvent::RedrawRequested => {
                            if let Err(error) = state.render() {
                                handle_surface_error(&mut state, error);
                            }
                        }
                        _ => {}
                    }
                }
                Event::AboutToWait => {
                    state.update_gpu_state();
                    window.request_redraw();
                }
                _ => {}
            }
        })?;
        Ok(())
    }
}
