use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use animation::{AnimTarget, Animation, AnimationDatabase, AnimationEvent, Animator, Easing};
use eui::{
    Button, ButtonEvent, ButtonStyle, HBox, Label, Panel, ProgressBar, ProgressBarStyle, Shadow,
    SharedFontAtlas, UiFrame, UiRuntime, UiScene, WidgetId, WrapBox,
};
use input::{InputFrame, InputManager, UiInputFrame};
use math::{Color32, CornerRadii, Hsva, UiMesh, Vec2};
use render::{RenderContext, ui::EuiRenderer};
use wgpu::{SurfaceError, SurfaceTargetUnsafe};
use winit::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{CursorIcon as WinitCursorIcon, Window, WindowAttributes},
};

#[derive(Clone, Copy)]
struct EasingPreset {
    title: &'static str,
    key: &'static str,
    description: &'static str,
}

const EASING_PRESETS: &[EasingPreset] = &[
    EasingPreset {
        title: "Linear Flow",
        key: "linear",
        description: "匀速推进，展示最纯粹的时间线。",
    },
    EasingPreset {
        title: "Ease",
        key: "ease",
        description: "柔和启程与停驻，适合任何界面过渡。",
    },
    EasingPreset {
        title: "Ease In Quad",
        key: "ease_in_quad",
        description: "缓慢起步，随后迅速提速的节奏。",
    },
    EasingPreset {
        title: "Ease Out Cubic",
        key: "ease_out_cubic",
        description: "快速出发，优雅滑入目标状态。",
    },
    EasingPreset {
        title: "Ease InOut Quint",
        key: "ease_in_out_quint",
        description: "戏剧性的渐入渐出，让动画更具张力。",
    },
    EasingPreset {
        title: "Ease Out Back",
        key: "ease_out_back",
        description: "带有轻盈回弹的冲刺感受。",
    },
    EasingPreset {
        title: "Ease Out Bounce",
        key: "ease_out_bounce",
        description: "连续的跳跃回弹，营造欢快动感。",
    },
    EasingPreset {
        title: "Ease InOut Elastic",
        key: "ease_in_out_elastic",
        description: "富有弹性的震荡节奏，适合强调动效。",
    },
    EasingPreset {
        title: "Ease InOut Expo",
        key: "ease_in_out_expo",
        description: "爆发式起步与指数式收束，充满能量。",
    },
    EasingPreset {
        title: "Ease InOut Circ",
        key: "ease_in_out_circ",
        description: "圆滑的加速与减速，极具沉浸感。",
    },
    EasingPreset {
        title: "Ease InOut Quad",
        key: "ease_in_out_quad",
        description: "平衡的节奏，适配大多数 UI 交互。",
    },
    EasingPreset {
        title: "Ease InOut Bounce",
        key: "ease_in_out_bounce",
        description: "双向弹跳的节奏，带来活泼的循环感。",
    },
];
const ANIMATION_DURATION: f32 = 1.2;

fn main() {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window_attributes = WindowAttributes::default()
        .with_title("UI Animation Showcase")
        .with_inner_size(PhysicalSize::new(960, 600));
    #[allow(deprecated)]
    let window = Arc::new(
        event_loop
            .create_window(window_attributes)
            .expect("failed to create window"),
    );

    let mut app = pollster::block_on(AnimationApp::new(window.clone()));

    #[allow(deprecated)]
    event_loop
        .run(move |event, target| {
            target.set_control_flow(ControlFlow::Poll);
            match event {
                Event::WindowEvent { event, window_id } if window_id == window.id() => {
                    if !app.handle_window_event(&event) {
                        match event {
                            WindowEvent::CloseRequested => target.exit(),
                            WindowEvent::Resized(size) => app.resize(size),
                            WindowEvent::ScaleFactorChanged { .. } => {
                                app.resize(window.inner_size());
                            }
                            WindowEvent::RedrawRequested => {
                                if let Err(err) = app.render() {
                                    match err {
                                        wgpu::SurfaceError::Lost => app.resize(app.current_size()),
                                        wgpu::SurfaceError::OutOfMemory => target.exit(),
                                        other => log::error!("render error: {other:?}"),
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Event::AboutToWait => {
                    app.advance();
                    window.request_redraw();
                }
                _ => {}
            }
        })
        .expect("event loop exited with error");
}

#[derive(Default)]
struct AnimatedShared {
    progress: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PlayState {
    Idle,
    Playing,
    Finished,
}

impl Default for PlayState {
    fn default() -> Self {
        PlayState::Idle
    }
}

struct AnimationApp {
    window: Arc<Window>,
    context: RenderContext<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    size: PhysicalSize<u32>,
    ui_renderer: EuiRenderer,
    ui: AnimationUi,
    input: InputManager,
    last_input: InputFrame,
    current_cursor_icon: Option<eui::CursorIcon>,
    animator: Animator,
    shared: Arc<Mutex<AnimatedShared>>,
    easing_index: usize,
    database: AnimationDatabase,
    play_state: PlayState,
    last_frame: Instant,
}

impl AnimationApp {
    async fn new(window: Arc<Window>) -> Self {
        let size = window.inner_size();

        let instance = Arc::new(wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        }));
        let surface_target = unsafe {
            SurfaceTargetUnsafe::from_window(window.as_ref())
                .expect("failed to create surface target")
        };
        let surface = unsafe { instance.create_surface_unsafe(surface_target) }
            .expect("failed to create surface");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .expect("failed to request adapter");
        let device_descriptor = wgpu::DeviceDescriptor {
            label: Some("animation ui device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        };
        let (device, queue) = adapter
            .request_device(&device_descriptor)
            .await
            .expect("failed to request device");
        let device = Arc::new(device);
        let queue = Arc::new(queue);

        let surface_caps = surface.get_capabilities(&adapter);
        let format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(surface_caps.formats[0]);
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        let mut context = RenderContext::new(
            instance.clone(),
            device.clone(),
            queue.clone(),
            Some(surface),
            None,
        );
        context.configure_surface(surface_config.clone());

        let mut ui = AnimationUi::new(0);
        let font_atlas = ui.font_atlas();
        let mut ui_renderer = EuiRenderer::new(device.as_ref(), format, font_atlas);
        ui_renderer.update_screen_uniform(queue.as_ref(), size.width as f32, size.height as f32);

        let mut app = Self {
            window,
            context,
            surface_config,
            size,
            ui_renderer,
            ui,
            input: InputManager::new(),
            last_input: InputFrame::default(),
            current_cursor_icon: None,
            animator: Animator::new(),
            shared: Arc::new(Mutex::new(AnimatedShared::default())),
            easing_index: 0,
            database: AnimationDatabase::new(),
            play_state: PlayState::Idle,
            last_frame: Instant::now(),
        };
        app.set_easing(0);
        app
    }

    fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        self.input.handle_window_event(event);
        false
    }

    fn current_size(&self) -> PhysicalSize<u32> {
        self.size
    }

    fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }
        self.size = new_size;
        self.surface_config.width = new_size.width;
        self.surface_config.height = new_size.height;
        self.context.configure_surface(self.surface_config.clone());
        self.ui_renderer.update_screen_uniform(
            self.context.queue(),
            new_size.width as f32,
            new_size.height as f32,
        );
    }

    fn advance(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;

        let frame = self.input.next_frame();
        self.last_input = frame;
        self.update_ui(dt);
    }

    fn update_ui(&mut self, dt: f32) {
        self.ui.apply_input(self.last_input.ui());
        let screen = Vec2::new(self.size.width as f32, self.size.height as f32);
        let frame = self.ui.run_frame(screen);
        let actions = self.ui.process_events(&frame);
        self.handle_ui_actions(actions);

        self.update_animation(dt);
        self.sync_animation_to_ui();

        let mesh = self.ui.render(screen);
        self.upload_mesh(mesh);
        self.apply_cursor_icon(frame.cursor_icon);
    }

    fn handle_ui_actions(&mut self, actions: UiActions) {
        if let Some(index) = actions.select_easing {
            self.set_easing(index);
        }
        if actions.start_animation {
            self.start_animation();
        }
    }

    fn current_preset(&self) -> &EasingPreset {
        &EASING_PRESETS[self.easing_index]
    }

    fn set_easing(&mut self, index: usize) {
        let clamped = index.min(EASING_PRESETS.len().saturating_sub(1));
        self.easing_index = clamped;
        self.ui.set_easing(self.easing_index);
        self.reset_animation_state();
    }

    fn reset_animation_state(&mut self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.progress = 0.0;
        }
        self.play_state = PlayState::Idle;
        self.animator = Animator::new();
        let _ = self.ui.set_progress(0.0);
        let preset = self.current_preset();
        self.ui
            .set_status(&format!("{} 已准备就绪，点击播放体验节奏。", preset.title));
        self.ui.set_status_background(None);
        self.ui.set_play_button_label("播放动画");
    }

    fn start_animation(&mut self) {
        self.animator = Animator::new();
        if let Ok(mut shared) = self.shared.lock() {
            shared.progress = 0.0;
        }

        let preset = self.current_preset();
        let curve = self
            .database
            .curve(preset.key)
            .unwrap_or_else(|| panic!("missing curve for {}", preset.key));

        let getter_state = Arc::clone(&self.shared);
        let setter_state = Arc::clone(&self.shared);
        let target = AnimTarget::new(
            move || getter_state.lock().map(|s| s.progress).unwrap_or(0.0),
            move |value: f32| {
                if let Ok(mut s) = setter_state.lock() {
                    s.progress = value.clamp(0.0, 1.0);
                }
            },
        );

        let mut animation = Animation::new(0.0f32, 1.0f32, ANIMATION_DURATION, curve, target);
        animation.on_start = Some(AnimationEvent {
            name: "animation_start".into(),
            payload: None,
        });
        animation.on_end = Some(AnimationEvent {
            name: "animation_end".into(),
            payload: None,
        });
        self.animator.add_anim(animation);

        self.play_state = PlayState::Playing;
        self.ui.set_status(&format!("{} 正在播放…", preset.title));
        self.ui.set_play_button_label("重新播放");
    }

    fn update_animation(&mut self, dt: f32) {
        self.animator.update(dt);
        if !self.animator.events.is_empty() {
            for event in self.animator.events.drain(..) {
                match event.name.as_str() {
                    "animation_start" => {
                        self.play_state = PlayState::Playing;
                    }
                    "animation_end" => {
                        if let Ok(mut shared) = self.shared.lock() {
                            shared.progress = 1.0;
                        }
                        self.play_state = PlayState::Finished;
                    }
                    _ => {}
                }
            }
        }
    }

    fn sync_animation_to_ui(&mut self) -> Color32 {
        let progress = self
            .shared
            .lock()
            .map(|s| s.progress)
            .unwrap_or_default()
            .clamp(0.0, 1.0);
        let color = self.ui.set_progress(progress);
        let preset = self.current_preset();

        match self.play_state {
            PlayState::Idle => {
                self.ui
                    .set_status(&format!("{} 已准备就绪，点击播放体验节奏。", preset.title));
                self.ui.set_status_background(None);
            }
            PlayState::Playing => {
                self.ui.set_status(&format!(
                    "{} 播放中 · {:>3}%",
                    preset.title,
                    (progress * 100.0).round()
                ));
                self.ui.set_status_background(Some(color));
            }
            PlayState::Finished => {
                self.ui
                    .set_status(&format!("{} 播放完成，继续探索其他节奏。", preset.title));
                self.ui
                    .set_status_background(Some(Color32::from_rgb(54, 88, 122)));
            }
        }

        color
    }

    fn upload_mesh(&mut self, mesh: UiMesh) {
        let device = self.context.device();
        let queue = self.context.queue();
        self.ui_renderer.ensure_font_texture(device, queue);
        self.ui_renderer.upload_mesh(device, &mesh);
    }

    fn apply_cursor_icon(&mut self, icon: Option<eui::CursorIcon>) {
        if self.current_cursor_icon == icon {
            return;
        }
        self.current_cursor_icon = icon;
        let mapped = icon
            .map(map_cursor_icon)
            .unwrap_or(WinitCursorIcon::Default);
        self.window.set_cursor(mapped);
    }

    fn render(&mut self) -> Result<(), SurfaceError> {
        let surface = self
            .context
            .surface()
            .expect("missing surface for rendering");
        let output = surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let device = self.context.device();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("animation ui encoder"),
        });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("animation ui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.08,
                            g: 0.08,
                            b: 0.1,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.ui_renderer.render(&mut pass);
        }

        self.context.queue().submit(Some(encoder.finish()));
        output.present();
        Ok(())
    }
}

struct AnimationUi {
    runtime: UiRuntime,
    subtitle_label: WidgetId,
    hero_panel: WidgetId,
    hero_badge: WidgetId,
    progress_bar: WidgetId,
    progress_label: WidgetId,
    status_label: WidgetId,
    play_button: WidgetId,
    preview_label: WidgetId,
    library_panel: WidgetId,
    card_container: WidgetId,
    cards: Vec<CardButton>,
    card_style: ButtonStyle,
    card_active_style: ButtonStyle,
    current_card: Option<usize>,
}

struct CardButton {
    widget: WidgetId,
    preset_index: usize,
}

impl AnimationUi {
    fn new(initial_index: usize) -> Self {
        let mut root = Panel::new();
        root.set_padding(32.0);
        root.set_spacing(24.0);

        let title_label = root.push(Label::new("UI 动画实验室"));
        let subtitle_label = root.push(Label::new("探索时间节奏与缓动的灵感库"));

        let mut nav = HBox::new();
        nav.set_spacing(12.0);
        nav.set_padding(Vec2::new(6.0, 6.0));
        let nav_items = [
            ("Transforms", false),
            ("Gradients", false),
            ("Time", true),
            ("SDFs", false),
            ("Masks", false),
            ("Patterns", false),
            ("Distortions", false),
            ("Utilities", false),
            ("Applications", false),
        ];
        let mut nav_entries = Vec::new();
        for (label, active) in nav_items {
            let id = nav.push(Label::new(label.to_uppercase()));
            nav_entries.push((id, active));
        }
        for (id, active) in &nav_entries {
            if let Some(widget) = nav.child_mut(*id) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    let style = label.style_mut();
                    style.font_size = 15.0;
                    style.text_color = if *active {
                        Color32::from_rgb(160, 200, 255)
                    } else {
                        Color32::from_rgb(120, 132, 160)
                    };
                    style.background = if *active {
                        Some(Color32::from_rgb(42, 62, 110))
                    } else {
                        Some(Color32::from_rgb(26, 28, 36))
                    };
                    style.padding = Vec2::new(14.0, 8.0);
                    style.corner_radii = CornerRadii::same(12.0);
                }
            }
        }
        let nav_id = root.add_child(Box::new(nav));

        let mut hero = Panel::new();
        hero.set_padding(28.0);
        hero.set_spacing(16.0);
        {
            let style = hero.style_mut();
            style.background = Some(Color32::from_rgb(28, 32, 44));
            style.border_color = Some(Color32::from_rgb(58, 76, 128));
            style.border_width = 1.0;
            style.corner_radii = CornerRadii::same(28.0);
            style.shadow = Some(Shadow {
                offset: Vec2::new(0.0, 18.0),
                spread: 0.0,
                blur: 32.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
            });
        }
        let hero_badge = hero.push(Label::new("Time Flow · Linear Flow"));
        let progress_bar = hero.push(ProgressBar::with_style(
            0.0,
            1.0,
            ProgressBarStyle {
                preferred_size: Vec2::new(460.0, 28.0),
                show_value: false,
                background: Color32::from_rgb(32, 36, 48),
                fill_color: Color32::from_rgb(90, 160, 250),
                border_color: Some(Color32::from_rgb(56, 64, 86)),
                border_width: 1.0,
                text_color: Color32::white(),
                font_size: 16.0,
            },
        ));
        let progress_label = hero.push(Label::new("进度 0% | 0.00s / 1.20s"));
        let status_label = hero.push(Label::new("准备就绪，选择一张卡片或直接播放。"));
        let play_button = hero.push(Button::new("播放动画"));
        let preview_label = hero.push(Label::new("预览：位移 0px"));

        if let Some(widget) = hero.child_mut(hero_badge) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 20.0;
                style.text_color = Color32::from_rgb(186, 210, 255);
                style.background = Some(Color32::from_rgb(34, 42, 68));
                style.padding = Vec2::new(16.0, 10.0);
                style.corner_radii = CornerRadii::same(18.0);
            }
        }
        if let Some(widget) = hero.child_mut(progress_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 17.0;
                style.text_color = Color32::from_rgb(210, 216, 240);
            }
        }
        if let Some(widget) = hero.child_mut(status_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 16.0;
                style.text_color = Color32::from_rgb(204, 210, 236);
                style.background = Some(Color32::from_rgb(34, 40, 56));
                style.padding = Vec2::new(14.0, 10.0);
                style.corner_radii = CornerRadii::same(14.0);
            }
        }
        if let Some(widget) = hero.child_mut(play_button) {
            if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                let style = button.style_mut();
                style.normal.background = Color32::from_rgb(86, 156, 255);
                style.hover.background = Color32::from_rgb(106, 176, 255);
                style.focus.background = Color32::from_rgb(96, 168, 255);
                style.pressed.background = Color32::from_rgb(66, 126, 225);
                style.normal.text_color = Color32::from_rgb(14, 18, 28);
                style.hover.text_color = Color32::from_rgb(14, 18, 28);
                style.focus.text_color = Color32::from_rgb(14, 18, 28);
                style.pressed.text_color = Color32::from_rgb(214, 224, 255);
                style.padding = Vec2::new(32.0, 16.0);
                style.font_size = 20.0;
                style.min_size = Vec2::new(220.0, 48.0);
                style.corner_radii = CornerRadii::same(18.0);
                style.shadow = Some(Shadow {
                    offset: Vec2::new(0.0, 10.0),
                    spread: 0.0,
                    blur: 24.0,
                    color: Color32::from_rgba_unmultiplied(0, 64, 128, 120),
                });
            }
        }
        if let Some(widget) = hero.child_mut(preview_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 17.0;
                style.text_color = Color32::from_rgb(224, 230, 255);
                style.background = Some(Color32::from_rgb(34, 40, 56));
                style.padding = Vec2::new(16.0, 12.0);
                style.corner_radii = CornerRadii::same(16.0);
            }
        }
        let hero_panel = root.add_child(Box::new(hero));

        let mut library = Panel::new();
        library.set_padding(20.0);
        library.set_spacing(16.0);
        {
            let style = library.style_mut();
            style.background = Some(Color32::from_rgb(24, 26, 36));
            style.border_color = Some(Color32::from_rgb(44, 48, 70));
            style.border_width = 1.0;
            style.corner_radii = CornerRadii::same(20.0);
            style.shadow = Some(Shadow {
                offset: Vec2::new(0.0, 12.0),
                spread: 0.0,
                blur: 26.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 90),
            });
        }
        let library_header = library.push(Label::new("时间曲线精选"));
        let mut wrap = WrapBox::new();
        wrap.set_spacing(Vec2::new(18.0, 18.0));
        wrap.set_padding(Vec2::new(6.0, 6.0));

        let card_style = Self::card_style();
        let card_active_style = Self::card_active_style();
        let mut cards = Vec::new();
        for (index, preset) in EASING_PRESETS.iter().enumerate() {
            let button = Button::new(format!(
                "{}
{}",
                preset.title, preset.description
            ))
            .with_style(card_style);
            let id = wrap.push(button);
            cards.push(CardButton {
                widget: id,
                preset_index: index,
            });
        }
        let card_container = library.add_child(Box::new(wrap));
        let loops_label = library.push(Label::new(
            "循环灵感\n· Linear Loop — 匀速往返\n· Ping Pong — 轻盈回弹\n· Time Warp — 惊喜延迟",
        ));

        if let Some(widget) = library.child_mut(library_header) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 19.0;
                style.text_color = Color32::from_rgb(196, 208, 240);
            }
        }
        if let Some(widget) = library.child_mut(loops_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 15.0;
                style.text_color = Color32::from_rgb(150, 162, 198);
                style.background = Some(Color32::from_rgb(30, 32, 44));
                style.padding = Vec2::new(16.0, 14.0);
                style.corner_radii = CornerRadii::same(14.0);
            }
        }
        let library_panel = root.add_child(Box::new(library));

        if let Some(widget) = root.child_mut(title_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 32.0;
                style.text_color = Color32::from_rgb(224, 230, 255);
                style.background = None;
            }
        }
        if let Some(widget) = root.child_mut(subtitle_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 18.0;
                style.text_color = Color32::from_rgb(168, 180, 210);
            }
        }
        if let Some(widget) = root.child_mut(nav_id) {
            if let Some(panel) = widget.as_any_mut().downcast_mut::<HBox>() {
                panel.set_spacing(12.0);
            }
        }

        let runtime = UiRuntime::new(UiScene::new(root));
        let mut ui = Self {
            runtime,
            subtitle_label,
            hero_panel,
            hero_badge,
            progress_bar,
            progress_label,
            status_label,
            play_button,
            preview_label,
            library_panel,
            card_container,
            cards,
            card_style,
            card_active_style,
            current_card: None,
        };
        let initial = initial_index.min(EASING_PRESETS.len().saturating_sub(1));
        ui.set_easing(initial);
        let _ = ui.set_progress(0.0);
        ui
    }

    fn font_atlas(&self) -> SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    fn run_frame(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    fn render(&mut self, size: Vec2) -> UiMesh {
        self.runtime.render(size)
    }

    fn process_events(&mut self, frame: &UiFrame) -> UiActions {
        let mut actions = UiActions::default();
        for (id, event) in &frame.button_events {
            if !matches!(event, ButtonEvent::Clicked) {
                continue;
            }
            if *id == self.play_button {
                actions.start_animation = true;
            } else if let Some(card) = self.cards.iter().find(|card| card.widget == *id) {
                actions.select_easing = Some(card.preset_index);
            }
        }
        actions
    }

    fn set_easing(&mut self, index: usize) {
        let clamped = index.min(EASING_PRESETS.len().saturating_sub(1));
        self.current_card = Some(clamped);
        let preset = &EASING_PRESETS[clamped];

        {
            let scene = self.runtime.scene_mut();
            let root = scene.root_mut();
            if let Some(widget) = root.child_mut(self.subtitle_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(format!("{} — {}", preset.title, preset.description));
                }
            }
        }

        self.with_hero_panel(|panel| {
            if let Some(widget) = panel.child_mut(self.hero_badge) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(format!("Time Flow · {}", preset.title));
                }
            }
        });

        self.highlight_cards(clamped);
    }

    fn set_play_button_label(&mut self, text: &str) {
        self.with_hero_panel(|panel| {
            if let Some(widget) = panel.child_mut(self.play_button) {
                if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                    button.set_label(text);
                }
            }
        });
    }

    fn set_status(&mut self, text: &str) {
        self.with_hero_panel(|panel| {
            if let Some(widget) = panel.child_mut(self.status_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(text);
                }
            }
        });
    }

    fn set_status_background(&mut self, color: Option<Color32>) {
        self.with_hero_panel(|panel| {
            if let Some(widget) = panel.child_mut(self.status_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    let style = label.style_mut();
                    style.background = color.or(Some(Color32::from_rgb(34, 40, 56)));
                }
            }
        });
    }

    fn set_progress(&mut self, value: f32) -> Color32 {
        let value = value.clamp(0.0, 1.0);
        let hue = (0.58 - value * 0.38).clamp(0.0, 1.0);
        let color = Color32::from(Hsva::new(hue, 0.75, 0.95, 1.0));

        self.with_hero_panel(|panel| {
            if let Some(widget) = panel.child_mut(self.progress_bar) {
                if let Some(bar) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                    bar.set_value(value);
                    let style = bar.style_mut();
                    style.fill_color = color;
                }
            }
            if let Some(widget) = panel.child_mut(self.progress_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(format!(
                        "进度 {:>3}% | {:>0.2}s / {:.2}s",
                        (value * 100.0).round(),
                        value * ANIMATION_DURATION,
                        ANIMATION_DURATION,
                    ));
                }
            }
            if let Some(widget) = panel.child_mut(self.preview_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    let rgba = color.to_rgba();
                    let brightness = (rgba[0] as f32 * 0.2126
                        + rgba[1] as f32 * 0.7152
                        + rgba[2] as f32 * 0.0722)
                        / 255.0;
                    let text_color = if brightness > 0.6 {
                        Color32::from_rgb(24, 24, 28)
                    } else {
                        Color32::from_rgb(240, 242, 248)
                    };
                    let style = label.style_mut();
                    style.background = Some(color);
                    style.text_color = text_color;
                    label.set_text(format!("预览：位移 {:>4.0}px", value * 320.0));
                }
            }
        });

        color
    }

    fn highlight_cards(&mut self, index: usize) {
        self.with_card_wrap(|wrap| {
            for card in &self.cards {
                if let Some(widget) = wrap.child_mut(card.widget) {
                    if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                        let style = if card.preset_index == index {
                            self.card_active_style
                        } else {
                            self.card_style
                        };
                        *button.style_mut() = style;
                    }
                }
            }
        });
    }

    fn with_hero_panel<F: FnOnce(&mut Panel)>(&mut self, f: F) {
        let scene = self.runtime.scene_mut();
        let root = scene.root_mut();
        if let Some(widget) = root.child_mut(self.hero_panel) {
            if let Some(panel) = widget.as_any_mut().downcast_mut::<Panel>() {
                f(panel);
            }
        }
    }

    fn with_card_wrap<F: FnOnce(&mut WrapBox)>(&mut self, f: F) {
        let scene = self.runtime.scene_mut();
        let root = scene.root_mut();
        if let Some(widget) = root.child_mut(self.library_panel) {
            if let Some(panel) = widget.as_any_mut().downcast_mut::<Panel>() {
                if let Some(container) = panel.child_mut(self.card_container) {
                    if let Some(wrap) = container.as_any_mut().downcast_mut::<WrapBox>() {
                        f(wrap);
                    }
                }
            }
        }
    }

    fn card_style() -> ButtonStyle {
        let mut style = ButtonStyle::default();
        style.normal.background = Color32::from_rgb(30, 32, 44);
        style.hover.background = Color32::from_rgb(40, 44, 60);
        style.focus.background = Color32::from_rgb(36, 40, 56);
        style.pressed.background = Color32::from_rgb(24, 28, 40);
        style.normal.text_color = Color32::from_rgb(204, 214, 240);
        style.hover.text_color = Color32::from_rgb(224, 230, 255);
        style.focus.text_color = Color32::from_rgb(224, 230, 255);
        style.pressed.text_color = Color32::from_rgb(188, 198, 226);
        style.normal.border_color = Some(Color32::from_rgb(46, 54, 84));
        style.hover.border_color = Some(Color32::from_rgb(66, 82, 134));
        style.focus.border_color = Some(Color32::from_rgb(80, 100, 156));
        style.pressed.border_color = Some(Color32::from_rgb(66, 82, 134));
        style.border_width = 1.0;
        style.padding = Vec2::new(20.0, 18.0);
        style.font_size = 18.0;
        style.min_size = Vec2::new(200.0, 120.0);
        style.corner_radii = CornerRadii::same(20.0);
        style.shadow = Some(Shadow {
            offset: Vec2::new(0.0, 10.0),
            spread: 0.0,
            blur: 24.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, 100),
        });
        style
    }

    fn card_active_style() -> ButtonStyle {
        let mut style = Self::card_style();
        style.normal.background = Color32::from_rgb(58, 88, 164);
        style.hover.background = Color32::from_rgb(72, 104, 188);
        style.focus.background = Color32::from_rgb(68, 100, 182);
        style.pressed.background = Color32::from_rgb(52, 82, 148);
        style.normal.text_color = Color32::from_rgb(235, 242, 255);
        style.hover.text_color = Color32::from_rgb(240, 246, 255);
        style.focus.text_color = Color32::from_rgb(240, 246, 255);
        style.pressed.text_color = Color32::from_rgb(220, 230, 250);
        style.normal.border_color = Some(Color32::from_rgb(96, 140, 220));
        style.hover.border_color = Some(Color32::from_rgb(108, 154, 232));
        style.focus.border_color = Some(Color32::from_rgb(116, 162, 240));
        style.shadow = Some(Shadow {
            offset: Vec2::new(0.0, 16.0),
            spread: 0.0,
            blur: 36.0,
            color: Color32::from_rgba_unmultiplied(32, 72, 180, 140),
        });
        style
    }
}
#[derive(Default)]
struct UiActions {
    start_animation: bool,
    select_easing: Option<usize>,
}

fn map_cursor_icon(icon: eui::CursorIcon) -> WinitCursorIcon {
    match icon {
        eui::CursorIcon::Default => WinitCursorIcon::Default,
        eui::CursorIcon::EwResize => WinitCursorIcon::EwResize,
        eui::CursorIcon::NsResize => WinitCursorIcon::NsResize,
        eui::CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        eui::CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
