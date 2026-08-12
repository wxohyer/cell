use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};

use animation::{AnimTarget, Animation, AnimationDatabase, AnimationEvent, Animator, Easing};
use eui::layout::PanelStyle;
use eui::widgets::button::ButtonVisual;
use eui::{
    Button, ButtonEvent, ButtonStyle, HBox, Label, Panel, ProgressBar, ProgressBarStyle,
    SharedFontAtlas, UiFrame, UiRuntime, UiScene, WidgetId,
};
use input::{InputFrame, InputManager, UiInputFrame};
use math::{Color32, CornerRadii, Hsva, UiMesh, Vec2};
use render::core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface};
use render::{ActivityTransition, FrameScheduler, UiMeshRenderer};
use wgpu::{Color, CurrentSurfaceTexture};
use winit::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::EventLoop,
    window::{CursorIcon as WinitCursorIcon, Window, WindowAttributes},
};

const ANIMATION_DURATION: f32 = 1.2;
const DEFAULT_PRESET_INDEX: usize = 2;

const NAV_LABELS: &[&str] = &[
    "TRANSFORMS",
    "GRADIENTS",
    "TIME",
    "MASKS",
    "PATTERNS",
    "DISTORTIONS",
    "UTILITIES",
    "APPLICATIONS",
];

const COLUMN_TITLES: &[(&str, &str)] = &[
    ("Linear Time", "基础时间驱动"),
    ("Easing Functions", "常用缓动预设"),
    ("Time Effects", "错觉与节奏"),
];

const PRESETS: &[PresetDefinition] = &[
    PresetDefinition {
        column: 0,
        title: "Linear Time",
        subtitle: "稳态推进",
        description: "保持恒定速度，适合加载条、轨道动画等基础案例。",
        preview: "↗︎ 平滑直线从起点到终点",
        key: "linear",
        easing: Easing::Linear,
        accent: Color32::from_rgb(118, 162, 255),
    },
    PresetDefinition {
        column: 0,
        title: "Linear Loop",
        subtitle: "往返循环",
        description: "利用正弦缓动模拟往返循环，让节奏更加柔和自然。",
        preview: "⇆ 匀速往返循环形成节奏",
        key: "loop_ping_pong",
        easing: Easing::SineInOut,
        accent: Color32::from_rgb(128, 212, 255),
    },
    PresetDefinition {
        column: 1,
        title: "Ease Out Sine",
        subtitle: "舒缓收尾",
        description: "快速启动并在尾部慢慢收束，常见于列表弹出和按钮反馈。",
        preview: "♪ 流畅减速的滑动",
        key: "ease_out_sine",
        easing: Easing::SineOut,
        accent: Color32::from_rgb(255, 168, 206),
    },
    PresetDefinition {
        column: 1,
        title: "Ease Out Cubic",
        subtitle: "渐缓落地",
        description: "立方缓动提供更强烈的动量感，让视觉焦点顺势落位。",
        preview: "⚡ 迅速入场、柔和停驻",
        key: "ease_out_cubic",
        easing: Easing::CubicOut,
        accent: Color32::from_rgb(255, 196, 153),
    },
    PresetDefinition {
        column: 1,
        title: "Ease InOut Quint",
        subtitle: "影院式质感",
        description: "五次方缓动兼具柔和和力量，适合大幅度场景过渡。",
        preview: "◇ 轻柔启停的呼吸感",
        key: "ease_in_out_quint",
        easing: Easing::QuintInOut,
        accent: Color32::from_rgb(198, 170, 255),
    },
    PresetDefinition {
        column: 1,
        title: "Ease Out Back",
        subtitle: "俏皮回弹",
        description: "在终点前略微超越再回弹，营造弹性十足的界面动效。",
        preview: "↺ 超越目标后迅速回弹",
        key: "ease_out_back",
        easing: Easing::BackOut,
        accent: Color32::from_rgb(255, 215, 150),
    },
    PresetDefinition {
        column: 2,
        title: "Time Displace 1",
        subtitle: "螺旋摆动",
        description: "通过弹性缓动模拟螺旋式时间位移，适合科幻界面点缀。",
        preview: "🌀 缓慢展开的螺旋",
        key: "time_displace_1",
        easing: Easing::ElasticOut,
        accent: Color32::from_rgb(136, 242, 205),
    },
    PresetDefinition {
        column: 2,
        title: "Time Displace 2",
        subtitle: "节拍跃迁",
        description: "指数缓动让节奏拥有明显的加速感，充满舞台灯光的跳跃感。",
        preview: "♪ 节奏分明的脉冲",
        key: "time_displace_2",
        easing: Easing::ExpoOut,
        accent: Color32::from_rgb(138, 224, 255),
    },
    PresetDefinition {
        column: 2,
        title: "Time Displace 3",
        subtitle: "光迹拖尾",
        description: "先慢后快的圆形节奏，营造由内向外散开的光迹感。",
        preview: "◎ 光圈逐渐铺陈",
        key: "time_displace_3",
        easing: Easing::CircInOut,
        accent: Color32::from_rgb(255, 184, 218),
    },
    PresetDefinition {
        column: 2,
        title: "Time Displace Warp",
        subtitle: "空间折返",
        description: "结合弹性与回弹的时域扭曲，打造科幻感十足的时空穿梭。",
        preview: "✶ 快速穿梭后的弧形回弹",
        key: "time_displace_warp",
        easing: Easing::ElasticInOut,
        accent: Color32::from_rgb(255, 142, 196),
    },
];

#[derive(Clone, Copy)]
struct PresetDefinition {
    column: usize,
    title: &'static str,
    subtitle: &'static str,
    description: &'static str,
    preview: &'static str,
    key: &'static str,
    easing: Easing,
    accent: Color32,
}

struct CardEntry {
    preset_index: usize,
    button: WidgetId,
    subtitle: WidgetId,
    column: WidgetId,
    styles: CardStyleSet,
    subtitle_normal: Color32,
    subtitle_selected: Color32,
}

struct CardStyleSet {
    normal: ButtonStyle,
    selected: ButtonStyle,
}

struct AnimationApp<'a> {
    window: Arc<Window>,
    bootstrap: RenderBootstrap<'a>,
    ui_renderer: UiMeshRenderer,
    ui: AnimationUi,
    input: InputManager,
    last_input: InputFrame,
    current_cursor_icon: Option<eui::CursorIcon>,
    animator: Animator,
    shared: Arc<Mutex<AnimatedShared>>,
    database: AnimationDatabase,
    play_state: PlayState,
    last_frame: Instant,
    selected_preset: usize,
    clear_color: Color,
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

impl<'a> AnimationApp<'a> {
    async fn new(window: Arc<Window>) -> Result<Self, BootstrapError> {
        let bootstrap = initialize(window.clone()).await?;
        let mut ui_renderer = UiMeshRenderer::new(&bootstrap.context);
        let mut database = AnimationDatabase::with_builtin_curves();
        for preset in PRESETS {
            let key = preset.key.to_string();
            let easing = preset.easing;
            database.register_curve_if_absent(key, || easing.curve());
        }

        let mut ui = AnimationUi::new(PRESETS, DEFAULT_PRESET_INDEX);
        let font_atlas = ui.font_atlas();
        ui_renderer.update_font_atlas(&bootstrap.context, &font_atlas);
        let image_atlas = ui.image_atlas();
        ui_renderer.update_image_atlas(&bootstrap.context, &image_atlas);
        ui_renderer.update_viewport(
            &bootstrap.context,
            bootstrap.config.width,
            bootstrap.config.height,
        );
        let mesh = ui.render(Vec2::new(
            bootstrap.config.width as f32,
            bootstrap.config.height as f32,
        ));
        ui_renderer.upload_mesh(&bootstrap.context, &mesh);

        let app = Self {
            window,
            bootstrap,
            ui_renderer,
            ui,
            input: InputManager::new(),
            last_input: InputFrame::default(),
            current_cursor_icon: None,
            animator: Animator::new(),
            shared: Arc::new(Mutex::new(AnimatedShared::default())),
            database,
            play_state: PlayState::Idle,
            last_frame: Instant::now(),
            selected_preset: DEFAULT_PRESET_INDEX,
            clear_color: Color {
                r: 0.06,
                g: 0.07,
                b: 0.1,
                a: 1.0,
            },
        };

        Ok(app)
    }

    fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        self.input.handle_window_event(event);
        false
    }

    fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if let Some(config) = resize_surface(&mut self.bootstrap, new_size) {
            self.ui_renderer
                .update_viewport(&self.bootstrap.context, config.width, config.height);
        }
    }

    fn reconfigure_surface(&mut self) {
        let width = self.bootstrap.config.width;
        let height = self.bootstrap.config.height;
        if let Some(config) = resize_surface(&mut self.bootstrap, PhysicalSize::new(width, height))
        {
            self.ui_renderer
                .update_viewport(&self.bootstrap.context, config.width, config.height);
        }
    }

    fn advance(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;

        let frame = self.input.next_frame();
        self.last_input = frame;
        self.update_ui(dt);
    }

    fn reset_frame_clock(&mut self) {
        self.last_frame = Instant::now();
    }

    fn update_ui(&mut self, dt: f32) {
        self.ui.apply_input(self.last_input.ui());
        let size = Vec2::new(
            self.bootstrap.config.width as f32,
            self.bootstrap.config.height as f32,
        );
        let frame = self.ui.run_frame(size);
        let actions = self.ui.process_events(&frame);

        if let Some(index) = actions.selected_preset {
            self.select_preset(index);
        }

        if actions.start_animation {
            self.start_animation();
        }

        self.update_animation(dt);
        let preset = &PRESETS[self.selected_preset];
        let progress_color = self.sync_animation_to_ui(preset);

        match self.play_state {
            PlayState::Playing => {
                self.ui
                    .set_status_highlight(Some(progress_color), preset.title, "动画进行中");
            }
            PlayState::Finished => {
                self.ui
                    .set_status_highlight(Some(progress_color), preset.title, "播放完成");
            }
            PlayState::Idle => {
                self.ui
                    .set_status_highlight(None, preset.title, "点击卡片或“播放动画”体验动效");
            }
        }

        let mesh = self.ui.render(size);
        let font_atlas = self.ui.font_atlas();
        self.ui_renderer
            .update_font_atlas(&self.bootstrap.context, &font_atlas);
        let image_atlas = self.ui.image_atlas();
        self.ui_renderer
            .update_image_atlas(&self.bootstrap.context, &image_atlas);
        self.ui_renderer.upload_mesh(&self.bootstrap.context, &mesh);
        self.apply_cursor_icon(frame.cursor_icon);
    }

    fn update_animation(&mut self, dt: f32) {
        self.animator.update(dt);
        if let Some(shared) = self.shared.lock().ok() {
            if matches!(self.play_state, PlayState::Playing) && shared.progress >= 1.0 {
                self.play_state = PlayState::Finished;
            }
        }

        if !self.animator.events.is_empty() {
            for event in self.animator.events.drain(..) {
                match event.name.as_str() {
                    "animation_start" => self.play_state = PlayState::Playing,
                    "animation_end" => self.play_state = PlayState::Finished,
                    _ => {}
                }
            }
        }
    }

    fn sync_animation_to_ui(&mut self, preset: &PresetDefinition) -> Color32 {
        let progress = self
            .shared
            .lock()
            .map(|shared| shared.progress)
            .unwrap_or(0.0);
        self.ui.update_progress(progress, preset)
    }

    fn render(&mut self) -> Result<(), CurrentSurfaceTexture> {
        self.ui_renderer
            .render_to_surface(&self.bootstrap.context, self.clear_color)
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

    fn reset_animation_state(&mut self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.progress = 0.0;
        }
        self.play_state = PlayState::Idle;
        self.animator = Animator::new();
        self.ui.reset_progress();
        let preset = &PRESETS[self.selected_preset];
        self.ui
            .set_status_highlight(None, preset.title, preset.description);
        self.ui.set_play_button_label("播放动画");
    }

    fn select_preset(&mut self, index: usize) {
        if index >= PRESETS.len() {
            return;
        }
        self.selected_preset = index;
        let preset = &PRESETS[index];
        self.ui.set_active_preset(preset, index);
        self.reset_animation_state();
    }

    fn start_animation(&mut self) {
        self.animator = Animator::new();
        if let Ok(mut shared) = self.shared.lock() {
            shared.progress = 0.0;
        }

        let preset = &PRESETS[self.selected_preset];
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
        self.ui.set_play_button_label("重新播放");
        self.ui
            .set_status_highlight(Some(preset.accent), preset.title, "动画进行中");
    }
}

struct AnimationUi {
    runtime: UiRuntime,
    nav_ids: Vec<WidgetId>,
    content_row: WidgetId,
    cards: Vec<CardEntry>,
    card_lookup: HashMap<WidgetId, usize>,
    play_button: WidgetId,
    progress_bar: WidgetId,
    progress_label: WidgetId,
    status_label: WidgetId,
    active_title_label: WidgetId,
    preview_label: WidgetId,
    selected_card: Option<usize>,
    active_accent: Color32,
    title_label: WidgetId,
    tagline_label: WidgetId,
}

impl AnimationUi {
    fn new(presets: &[PresetDefinition], default_index: usize) -> Self {
        let mut panel = Panel::with_style(root_panel_style());
        panel.set_padding(32.0);
        panel.set_spacing(18.0);

        let title_label = panel.push(Label::new("UI MATERIAL LAB"));
        let tagline_label = panel.push(Label::new("Time-based animation playground"));

        let mut nav_bar = HBox::new();
        nav_bar.set_spacing(14.0);
        nav_bar.set_padding(Vec2::new(4.0, 0.0));
        let mut nav_ids = Vec::new();
        for (index, label) in NAV_LABELS.iter().enumerate() {
            let style = nav_button_style(index == 2);
            let button = Button::new(*label).with_style(style);
            let id = nav_bar.push(button);
            nav_ids.push(id);
        }
        let nav_id = panel.add_child(Box::new(nav_bar));

        let active_title_label = panel.push(Label::new("选择一个缓动预设开始预览"));
        let preview_label = panel.push(Label::new("预览提示：点击右侧卡片，感受时间曲线的节奏"));

        let mut content_row = HBox::new();
        content_row.set_spacing(24.0);

        let mut cards = Vec::new();
        let mut card_lookup = HashMap::new();

        for (column_index, (title, subtitle)) in COLUMN_TITLES.iter().enumerate() {
            let mut column_panel = Panel::with_style(column_panel_style());
            column_panel.set_padding(20.0);
            column_panel.set_spacing(16.0);

            let heading_id = column_panel.push(Label::new(*title));
            let subheading_id = column_panel.push(Label::new(*subtitle));
            let column_id = column_panel.id();

            configure_column_heading(&mut column_panel, heading_id, subheading_id);

            for (preset_index, preset) in presets
                .iter()
                .enumerate()
                .filter(|(_, preset)| preset.column == column_index)
            {
                let styles = card_style_set(preset.accent);
                let button = Button::new(preset.title).with_style(styles.normal);
                let button_id = column_panel.push(button);
                let mut subtitle_label = Label::new(preset.subtitle);
                {
                    let style = subtitle_label.style_mut();
                    style.font_size = 15.0;
                    style.text_color = Color32::from_rgb(170, 188, 220);
                    style.padding = Vec2::new(4.0, 0.0);
                }
                let subtitle_id = column_panel.push(subtitle_label);

                cards.push(CardEntry {
                    preset_index,
                    button: button_id,
                    subtitle: subtitle_id,
                    column: column_id,
                    styles,
                    subtitle_normal: Color32::from_rgb(170, 188, 220),
                    subtitle_selected: preset.accent,
                });
                card_lookup.insert(button_id, preset_index);
            }

            content_row.add_child(Box::new(column_panel));
        }

        let content_row_id = panel.add_child(Box::new(content_row));

        let mut progress_style = ProgressBarStyle::default();
        progress_style.preferred_size = Vec2::new(480.0, 26.0);
        progress_style.background = Color32::from_rgb(34, 38, 48);
        progress_style.fill_color = Color32::from_rgb(118, 162, 255);
        progress_style.border_color = Some(Color32::from_rgb(64, 72, 90));
        progress_style.text_color = Color32::from_rgb(220, 226, 250);
        progress_style.font_size = 14.0;
        progress_style.show_value = false;

        let status_label = panel.push(Label::new("点击卡片预览缓动动效"));
        let progress_label = panel.push(Label::new("进度：0%"));
        let progress_bar = panel.push(ProgressBar::with_style(0.0, 1.0, progress_style));

        let play_button_style = primary_button_style(Color32::from_rgb(118, 162, 255));
        let play_button = panel.push(Button::new("播放动画").with_style(play_button_style));

        let runtime = UiRuntime::new(UiScene::new(panel));
        let mut ui = Self {
            runtime,
            nav_ids,
            content_row: content_row_id,
            cards,
            card_lookup,
            play_button,
            progress_bar,
            progress_label,
            status_label,
            active_title_label,
            preview_label,
            selected_card: None,
            active_accent: Color32::from_rgb(118, 162, 255),
            title_label,
            tagline_label,
        };

        ui.configure_initial_styles(nav_id);
        let preset = &presets[default_index];
        ui.set_active_preset(preset, default_index);
        ui.reset_progress();
        ui
    }

    fn font_atlas(&self) -> SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn image_atlas(&self) -> eui::SharedImageAtlas {
        self.runtime.image_atlas()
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
            } else if let Some(&index) = self.card_lookup.get(id) {
                actions.selected_preset = Some(index);
                actions.start_animation = true;
            }
        }
        actions
    }

    fn configure_initial_styles(&mut self, nav_id: WidgetId) {
        let scene = self.runtime.scene_mut();
        let root = scene.root_mut();

        if let Some(widget) = root.child_mut(self.title_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 36.0;
                style.text_color = Color32::from_rgb(226, 232, 255);
                style.background = None;
            }
        }

        if let Some(widget) = root.child_mut(self.tagline_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 18.0;
                style.text_color = Color32::from_rgb(170, 182, 210);
                style.background = None;
                style.padding = Vec2::new(2.0, 0.0);
            }
        }

        if let Some(widget) = root.child_mut(nav_id) {
            if let Some(hbox) = widget.as_any_mut().downcast_mut::<HBox>() {
                for id in &self.nav_ids {
                    if let Some(button) = hbox
                        .child_mut(*id)
                        .and_then(|w| w.as_any_mut().downcast_mut::<Button>())
                    {
                        button.set_enabled(false);
                    }
                }
            }
        }

        if let Some(widget) = root.child_mut(self.active_title_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 22.0;
                style.text_color = Color32::from_rgb(210, 220, 252);
                style.background = None;
            }
        }

        if let Some(widget) = root.child_mut(self.preview_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 16.0;
                style.text_color = Color32::from_rgb(160, 178, 210);
                style.background = Some(Color32::from_rgba_unmultiplied(30, 34, 44, 200));
                style.padding = Vec2::new(12.0, 10.0);
                style.border_color = Some(Color32::from_rgb(54, 62, 80));
            }
        }

        if let Some(widget) = root.child_mut(self.status_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 16.0;
                style.background = Some(Color32::from_rgba_unmultiplied(32, 36, 48, 200));
                style.text_color = Color32::from_rgb(210, 220, 246);
                style.padding = Vec2::new(12.0, 10.0);
                style.border_color = Some(Color32::from_rgb(52, 60, 78));
            }
        }

        if let Some(widget) = root.child_mut(self.progress_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 15.0;
                style.text_color = Color32::from_rgb(198, 208, 240);
                style.background = None;
            }
        }

        if let Some(widget) = root.child_mut(self.play_button) {
            if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                button.set_enabled(true);
            }
        }
    }

    fn set_active_preset(&mut self, preset: &PresetDefinition, index: usize) {
        self.selected_card = Some(index);
        self.active_accent = preset.accent;

        let scene = self.runtime.scene_mut();
        let root = scene.root_mut();

        if let Some(widget) = root.child_mut(self.active_title_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(format!("{} · {}", preset.title, preset.subtitle));
                let style = label.style_mut();
                style.text_color = Color32::from_rgb(220, 228, 255);
            }
        }

        if let Some(widget) = root.child_mut(self.preview_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(format!("预览提示：{}", preset.preview));
            }
        }

        if let Some(widget) = root.child_mut(self.progress_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(format!("进度：0% · {}", preset.title));
            }
        }

        if let Some(widget) = root.child_mut(self.progress_bar) {
            if let Some(bar) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                bar.set_value(0.0);
                let style = bar.style_mut();
                style.fill_color = preset.accent;
            }
        }

        if let Some(widget) = root.child_mut(self.play_button) {
            if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                *button.style_mut() = primary_button_style(preset.accent);
            }
        }

        self.set_status_highlight(None, preset.title, preset.description);
        self.apply_card_styles(index);
    }

    fn reset_progress(&mut self) {
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.progress_bar)
        {
            if let Some(bar) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                bar.set_value(0.0);
            }
        }
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.progress_label)
        {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text("进度：0%");
            }
        }
    }

    fn update_progress(&mut self, value: f32, preset: &PresetDefinition) -> Color32 {
        let progress = value.clamp(0.0, 1.0);
        let scene = self.runtime.scene_mut();
        let root = scene.root_mut();

        if let Some(widget) = root.child_mut(self.progress_bar) {
            if let Some(bar) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                bar.set_value(progress);
                let style = bar.style_mut();
                style.fill_color = preset.accent;
            }
        }

        if let Some(widget) = root.child_mut(self.progress_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(format!("进度：{:.0}% · {}", progress * 100.0, preset.title));
            }
        }

        tint_color(self.active_accent, 0.7, 1.1, 220)
    }

    fn set_play_button_label(&mut self, text: &str) {
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.play_button)
        {
            if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                button.set_label(text);
            }
        }
    }

    fn set_status_highlight(&mut self, highlight: Option<Color32>, title: &str, subtitle: &str) {
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.status_label)
        {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(format!("{} · {}", title, subtitle));
                let style = label.style_mut();
                if let Some(color) = highlight {
                    style.background = Some(tint_color(color, 0.6, 0.55, 200));
                    style.border_color = Some(tint_color(color, 0.8, 0.7, 240));
                    style.text_color = Color32::from_rgb(240, 244, 255);
                } else {
                    style.background = Some(Color32::from_rgba_unmultiplied(32, 36, 48, 200));
                    style.border_color = Some(Color32::from_rgb(52, 60, 78));
                    style.text_color = Color32::from_rgb(210, 220, 246);
                }
            }
        }
    }

    fn apply_card_styles(&mut self, selected: usize) {
        let scene = self.runtime.scene_mut();
        let root = scene.root_mut();
        let mut content_hbox = match root.child_mut(self.content_row) {
            Some(widget) => widget.as_any_mut().downcast_mut::<HBox>(),
            None => None,
        };

        if let Some(hbox) = content_hbox.as_deref_mut() {
            for card in &self.cards {
                if let Some(column_widget) = hbox.child_mut(card.column) {
                    if let Some(panel) = column_widget.as_any_mut().downcast_mut::<Panel>() {
                        if let Some(button) = panel.child_button_mut(card.button) {
                            if card.preset_index == selected {
                                *button.style_mut() = card.styles.selected;
                            } else {
                                *button.style_mut() = card.styles.normal;
                            }
                        }
                        if let Some(widget) = panel.child_mut(card.subtitle) {
                            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                                let style = label.style_mut();
                                style.text_color = if card.preset_index == selected {
                                    card.subtitle_selected
                                } else {
                                    card.subtitle_normal
                                };
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct UiActions {
    selected_preset: Option<usize>,
    start_animation: bool,
}

fn root_panel_style() -> PanelStyle {
    let mut style = PanelStyle::default();
    style.background = Some(Color32::from_rgb(22, 26, 34));
    style.border_color = Some(Color32::from_rgb(40, 46, 58));
    style.corner_radii = CornerRadii::same(18.0);
    style.shadow = Some(eui::frame::Shadow {
        offset: Vec2::new(0.0, 12.0),
        spread: 0.0,
        blur: 36.0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
    });
    style
}

fn column_panel_style() -> PanelStyle {
    let mut style = PanelStyle::default();
    style.background = Some(Color32::from_rgba_unmultiplied(30, 34, 46, 240));
    style.border_color = Some(Color32::from_rgb(52, 60, 78));
    style.corner_radii = CornerRadii::same(20.0);
    style.shadow = Some(eui::frame::Shadow {
        offset: Vec2::new(0.0, 10.0),
        spread: 0.0,
        blur: 28.0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
    });
    style
}

fn configure_column_heading(panel: &mut Panel, heading_id: WidgetId, subtitle_id: WidgetId) {
    if let Some(widget) = panel.child_mut(heading_id) {
        if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
            let style = label.style_mut();
            style.font_size = 22.0;
            style.text_color = Color32::from_rgb(220, 230, 255);
            style.background = None;
        }
    }
    if let Some(widget) = panel.child_mut(subtitle_id) {
        if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
            let style = label.style_mut();
            style.font_size = 15.0;
            style.text_color = Color32::from_rgb(160, 176, 210);
            style.background = None;
        }
    }
}

fn nav_button_style(active: bool) -> ButtonStyle {
    let mut style = ButtonStyle::default();
    style.corner_radii = CornerRadii::same(18.0);
    style.padding = Vec2::new(18.0, 10.0);
    style.font_size = 15.0;
    style.min_size = Vec2::new(0.0, 0.0);
    style.shadow = None;
    style.border_width = 1.0;

    if active {
        let accent = Color32::from_rgb(110, 160, 255);
        let border = Some(Color32::from_rgb(150, 190, 255));
        style.normal = ButtonVisual::new(accent, Color32::from_rgb(20, 24, 32), border);
        style.hover = style.normal;
        style.focus = style.normal;
        style.pressed = ButtonVisual::new(
            tint_color(accent, 1.0, 0.9, 255),
            Color32::from_rgb(20, 24, 32),
            border,
        );
        style.disabled = style.normal;
    } else {
        let base = Color32::from_rgba_unmultiplied(30, 34, 46, 220);
        let hover = Color32::from_rgba_unmultiplied(44, 50, 64, 240);
        let border = Some(Color32::from_rgba_unmultiplied(58, 66, 84, 240));
        style.normal = ButtonVisual::new(base, Color32::from_rgb(176, 184, 210), border);
        style.hover = ButtonVisual::new(hover, Color32::from_rgb(210, 218, 240), border);
        style.focus = ButtonVisual::new(
            hover,
            Color32::from_rgb(226, 232, 255),
            Some(Color32::from_rgb(96, 118, 168)),
        );
        style.pressed = ButtonVisual::new(
            Color32::from_rgba_unmultiplied(26, 30, 40, 220),
            Color32::from_rgb(200, 206, 232),
            border,
        );
        style.disabled = style.normal;
    }

    style
}

fn primary_button_style(accent: Color32) -> ButtonStyle {
    let mut style = ButtonStyle::default();
    style.corner_radii = CornerRadii::same(16.0);
    style.padding = Vec2::new(28.0, 14.0);
    style.font_size = 18.0;
    style.min_size = Vec2::new(0.0, 0.0);
    style.border_width = 1.0;

    let normal_bg = tint_color(accent, 0.9, 1.05, 255);
    let hover_bg = tint_color(accent, 1.0, 1.15, 255);
    let pressed_bg = tint_color(accent, 0.9, 0.95, 255);
    let border = Some(tint_color(accent, 1.0, 1.2, 255));
    style.normal = ButtonVisual::new(normal_bg, Color32::from_rgb(24, 26, 34), border);
    style.hover = ButtonVisual::new(hover_bg, Color32::from_rgb(18, 20, 28), border);
    style.focus = ButtonVisual::new(hover_bg, Color32::from_rgb(18, 20, 28), border);
    style.pressed = ButtonVisual::new(pressed_bg, Color32::from_rgb(22, 24, 32), border);
    style.disabled = ButtonVisual::new(
        Color32::from_rgb(64, 68, 82),
        Color32::from_rgb(190, 196, 214),
        border,
    );
    style.shadow = Some(eui::frame::Shadow {
        offset: Vec2::new(0.0, 6.0),
        spread: 0.0,
        blur: 22.0,
        color: tint_color(accent, 0.8, 1.1, 120),
    });
    style
}

fn card_style_set(accent: Color32) -> CardStyleSet {
    let mut base = ButtonStyle::default();
    base.corner_radii = CornerRadii::same(20.0);
    base.padding = Vec2::new(20.0, 18.0);
    base.font_size = 20.0;
    base.min_size = Vec2::new(220.0, 124.0);
    base.border_width = 1.2;
    base.shadow = Some(eui::frame::Shadow {
        offset: Vec2::new(0.0, 8.0),
        spread: 0.0,
        blur: 24.0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 90),
    });

    let border = Some(tint_color(accent, 0.9, 0.9, 255));
    base.normal = ButtonVisual::new(
        tint_color(accent, 0.45, 0.5, 255),
        Color32::from_rgb(228, 234, 255),
        border,
    );
    base.hover = ButtonVisual::new(
        tint_color(accent, 0.55, 0.6, 255),
        Color32::from_rgb(238, 244, 255),
        border,
    );
    base.focus = ButtonVisual::new(
        tint_color(accent, 0.6, 0.65, 255),
        Color32::from_rgb(240, 246, 255),
        border,
    );
    base.pressed = ButtonVisual::new(
        tint_color(accent, 0.5, 0.45, 255),
        Color32::from_rgb(226, 232, 248),
        border,
    );
    base.disabled = ButtonVisual::new(
        Color32::from_rgb(50, 56, 70),
        Color32::from_rgb(170, 180, 196),
        border,
    );

    let mut selected = base;
    selected.normal = ButtonVisual::new(
        tint_color(accent, 0.75, 0.75, 255),
        Color32::from_rgb(18, 22, 28),
        Some(tint_color(accent, 1.1, 1.1, 255)),
    );
    selected.hover = ButtonVisual::new(
        tint_color(accent, 0.85, 0.85, 255),
        Color32::from_rgb(14, 18, 24),
        Some(tint_color(accent, 1.2, 1.2, 255)),
    );
    selected.focus = selected.hover;
    selected.pressed = ButtonVisual::new(
        tint_color(accent, 0.75, 0.65, 255),
        Color32::from_rgb(18, 20, 26),
        Some(tint_color(accent, 1.1, 1.1, 255)),
    );

    CardStyleSet {
        normal: base,
        selected,
    }
}

fn tint_color(color: Color32, saturation_scale: f32, value_scale: f32, alpha: u8) -> Color32 {
    let mut hsv = Hsva::from(color);
    hsv.s = (hsv.s * saturation_scale).clamp(0.0, 1.0);
    hsv.v = (hsv.v * value_scale).clamp(0.05, 1.2);
    let converted = Color32::from(hsv);
    let [r, g, b, _] = converted.to_rgba();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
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

fn main() {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window_attributes = WindowAttributes::default()
        .with_title("UI Animation Showcase")
        .with_inner_size(PhysicalSize::new(1180, 760));
    #[allow(deprecated)]
    let window = Arc::new(
        event_loop
            .create_window(window_attributes)
            .expect("failed to create window"),
    );

    let mut app = pollster::block_on(AnimationApp::new(window.clone()))
        .expect("failed to initialize animation app");
    let mut scheduler = FrameScheduler::default();

    #[allow(deprecated)]
    event_loop
        .run(move |event, target| match event {
            Event::WindowEvent { event, window_id } if window_id == window.id() => {
                if scheduler.handle_window_event(&event) == ActivityTransition::Resumed {
                    app.reset_frame_clock();
                }
                if !app.handle_window_event(&event) {
                    match event {
                        WindowEvent::CloseRequested => target.exit(),
                        WindowEvent::Resized(size) => app.resize(size),
                        WindowEvent::ScaleFactorChanged { .. } => {
                            app.resize(window.inner_size());
                        }
                        WindowEvent::RedrawRequested => {
                            if scheduler.is_active() {
                                app.advance();
                            }
                            if scheduler.is_active()
                                && let Err(err) = app.render()
                            {
                                match err {
                                    CurrentSurfaceTexture::Lost => app.reconfigure_surface(),
                                    other => {
                                        log::error!("render error: {other:?}");
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::Suspended => {
                scheduler.set_suspended(true);
            }
            Event::Resumed => {
                if scheduler.set_suspended(false) == ActivityTransition::Resumed {
                    app.reset_frame_clock();
                }
            }
            Event::AboutToWait => {
                scheduler.request_redraw_if_due(&window);
                target.set_control_flow(scheduler.control_flow());
            }
            _ => {}
        })
        .expect("event loop exited with error");
}
