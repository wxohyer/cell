use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use animation::{AnimTarget, Animation, AnimationDatabase, AnimationEvent, Animator};
use eui::widgets::button::ButtonVisual;
use eui::{
    Button, ButtonEvent, ButtonStyle, CornerRadii, CursorIcon, Label, LabelStyle, Panel,
    PanelStyle, ProgressBar, ProgressBarStyle, Shadow, SharedFontAtlas, SizeBox, Text, TextStyle,
    UiFrame, UiRuntime, Widget, WidgetId, WrapBox,
};
use input::{InputFrame, InputManager, UiInputFrame};
use math::{Color32, Hsva, UiMesh, Vec2};
use render::{UiRenderHost, UiRenderHostError};
use wgpu::SurfaceError;
use winit::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{CursorIcon as WinitCursorIcon, Window, WindowAttributes},
};

const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.07,
    g: 0.09,
    b: 0.16,
    a: 1.0,
};

fn main() {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window_attributes = WindowAttributes::default()
        .with_title("Animation Material Lab")
        .with_inner_size(PhysicalSize::new(1180, 720));
    #[allow(deprecated)]
    let window = Arc::new(
        event_loop
            .create_window(window_attributes)
            .expect("failed to create window"),
    );

    let mut app = pollster::block_on(AnimationApp::new(window.clone()))
        .expect("failed to initialize animation app");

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
                                        SurfaceError::Lost => app.resize(app.current_size()),
                                        SurfaceError::OutOfMemory => target.exit(),
                                        SurfaceError::Timeout => {
                                            log::warn!("surface timeout during redraw")
                                        }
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

struct AnimationApp {
    window: Arc<Window>,
    render_host: UiRenderHost,
    ui: DemoUi,
    input: InputManager,
    last_input: InputFrame,
    current_cursor_icon: Option<CursorIcon>,
    animator: Animator,
    cards: Vec<CardState>,
    database: AnimationDatabase,
    last_frame: Instant,
}

impl AnimationApp {
    async fn new(window: Arc<Window>) -> Result<Self, UiRenderHostError> {
        let ui = DemoUi::new(CARD_DEFINITIONS);
        let font_atlas = ui.font_atlas();
        let mut render_host = UiRenderHost::new(window.clone(), font_atlas.clone()).await?;

        let mut cards = Vec::with_capacity(CARD_DEFINITIONS.len());
        for definition in CARD_DEFINITIONS {
            cards.push(CardState {
                definition,
                shared: Arc::new(Mutex::new(CardShared { progress: 0.0 })),
                play_state: PlayState::Idle,
                next_direction: Direction::Forward,
                current_direction: Direction::Forward,
            });
        }

        let mut app = Self {
            window,
            render_host,
            ui,
            input: InputManager::new(),
            last_input: InputFrame::default(),
            current_cursor_icon: None,
            animator: Animator::new(),
            cards,
            database: AnimationDatabase::with_builtin_curves(),
            last_frame: Instant::now(),
        };

        for index in 0..app.cards.len() {
            if app.cards[index].definition.auto_start {
                app.start_card(index, true, false);
            }
        }
        app.sync_cards_to_ui();

        Ok(app)
    }

    fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        self.input.handle_window_event(event);
        false
    }

    fn current_size(&self) -> PhysicalSize<u32> {
        self.render_host.size()
    }

    fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }
        self.render_host.resize(new_size);
    }

    fn advance(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;

        let frame = self.input.next_frame();
        self.last_input = frame;
        self.ui.apply_input(self.last_input.ui());

        let size = self.render_host.size();
        let screen = Vec2::new(size.width as f32, size.height as f32);
        let frame = self.ui.run_frame(screen);
        let actions = self.ui.process_events(&frame);
        for index in actions.triggered_cards {
            self.start_card(index, true, true);
        }
        self.update_cards(dt);
        self.sync_cards_to_ui();

        let mesh = self.ui.render(screen);
        self.render_host.upload(&mesh);
        self.apply_cursor_icon(frame.cursor_icon);
    }

    fn update_cards(&mut self, dt: f32) {
        self.animator.update(dt);
        let events: Vec<_> = self.animator.events.drain(..).collect();
        for event in events {
            if let Some(rest) = event.name.strip_prefix("card_") {
                if let Some((index_str, phase)) = rest.split_once('_') {
                    if let Ok(index) = index_str.parse::<usize>() {
                        match phase {
                            "start" => self.on_card_start(index),
                            "end" => self.on_card_end(index),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    fn sync_cards_to_ui(&mut self) {
        for (index, card) in self.cards.iter().enumerate() {
            let progress = card
                .shared
                .lock()
                .map(|state| state.progress)
                .unwrap_or_default()
                .clamp(0.0, 1.0);
            self.ui
                .set_card_progress(index, progress, card.definition.accent);

            let label = match card.play_state {
                PlayState::Idle => "播放",
                PlayState::Playing => {
                    if card.definition.loop_restart {
                        "循环中"
                    } else {
                        "播放中"
                    }
                }
                PlayState::Finished => "重播",
            };
            self.ui.set_card_button_label(index, label);

            let visual = match card.play_state {
                PlayState::Idle => CardVisualState::Idle,
                PlayState::Playing => CardVisualState::Playing,
                PlayState::Finished => CardVisualState::Finished,
            };
            self.ui.set_card_visual(
                index,
                visual,
                card.definition.accent,
                card.definition.loop_restart,
            );
        }
    }

    fn start_card(&mut self, index: usize, reset_cycle: bool, from_user: bool) {
        if index >= self.cards.len() {
            return;
        }

        let (
            curve_key,
            duration,
            accent,
            title,
            subtitle,
            looping,
            direction,
            getter_state,
            setter_state,
        ) = {
            let card = &mut self.cards[index];
            if reset_cycle {
                card.next_direction = Direction::Forward;
            }
            let direction = card.next_direction;
            if let Ok(mut shared) = card.shared.lock() {
                shared.progress = direction.start_value();
            }
            card.play_state = PlayState::Playing;
            card.current_direction = direction;
            if card.definition.ping_pong {
                card.next_direction = card.next_direction.toggled();
            } else {
                card.next_direction = Direction::Forward;
            }
            (
                card.definition.curve_key,
                card.definition.duration,
                card.definition.accent,
                card.definition.title,
                card.definition.subtitle,
                card.definition.loop_restart,
                direction,
                Arc::clone(&card.shared),
                Arc::clone(&card.shared),
            )
        };

        let curve = self
            .database
            .curve(curve_key)
            .unwrap_or_else(|| panic!("missing curve for {curve_key}"));

        let target = AnimTarget::new(
            move || {
                getter_state
                    .lock()
                    .map(|s| s.progress)
                    .unwrap_or(direction.start_value())
            },
            move |value: f32| {
                if let Ok(mut state) = setter_state.lock() {
                    state.progress = value.clamp(0.0, 1.0);
                }
            },
        );

        let mut animation = Animation::new(
            direction.start_value(),
            direction.end_value(),
            duration,
            curve,
            target,
        );
        animation.on_start = Some(AnimationEvent {
            name: format!("card_{index}_start"),
            payload: None,
        });
        animation.on_end = Some(AnimationEvent {
            name: format!("card_{index}_end"),
            payload: None,
        });
        self.animator.add_anim(animation);

        self.ui
            .set_card_visual(index, CardVisualState::Playing, accent, looping);
        if looping {
            self.ui.set_card_button_label(index, "循环中");
        } else {
            self.ui.set_card_button_label(index, "播放中");
        }

        if from_user {
            self.ui
                .set_status(&format!("准备播放：{title} · {subtitle}"));
            self.ui.set_active_card(Some((title, subtitle)));
        }
    }

    fn on_card_start(&mut self, index: usize) {
        if let Some(card) = self.cards.get(index) {
            let title = card.definition.title;
            let subtitle = card.definition.subtitle;
            self.ui.set_status(&format!("播放中：{title} · {subtitle}"));
            self.ui.set_active_card(Some((title, subtitle)));
        }
    }

    fn on_card_end(&mut self, index: usize) {
        if index >= self.cards.len() {
            return;
        }

        let (looping, accent, title, subtitle, finished_direction) = {
            let card = &mut self.cards[index];
            if !card.definition.loop_restart {
                card.play_state = PlayState::Finished;
            }
            let end_direction = card.current_direction;
            if let Ok(mut shared) = card.shared.lock() {
                shared.progress = end_direction.end_value();
            }
            (
                card.definition.loop_restart,
                card.definition.accent,
                card.definition.title,
                card.definition.subtitle,
                end_direction,
            )
        };

        if looping {
            self.ui
                .set_status(&format!("循环播放：{title} · {subtitle}"));
            self.ui
                .set_card_visual(index, CardVisualState::Playing, accent, true);
            self.ui.set_card_button_label(index, "循环中");
            self.start_card(index, false, false);
        } else {
            self.ui
                .set_status(&format!("播放完成：{title} · {subtitle}"));
            self.ui
                .set_card_visual(index, CardVisualState::Finished, accent, false);
            self.ui.set_card_button_label(index, "重播");
        }
    }

    fn render(&mut self) -> Result<(), SurfaceError> {
        self.render_host.render(CLEAR_COLOR)
    }

    fn apply_cursor_icon(&mut self, icon: Option<CursorIcon>) {
        if self.current_cursor_icon == icon {
            return;
        }
        self.current_cursor_icon = icon;
        let mapped = icon
            .map(map_cursor_icon)
            .unwrap_or(WinitCursorIcon::Default);
        self.window.set_cursor(mapped);
    }
}

struct CardState {
    definition: &'static CardDefinition,
    shared: Arc<Mutex<CardShared>>,
    play_state: PlayState,
    next_direction: Direction,
    current_direction: Direction,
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

#[derive(Clone, Copy)]
struct CardShared {
    progress: f32,
}

#[derive(Clone, Copy, Debug)]
enum Direction {
    Forward,
    Backward,
}

impl Direction {
    fn toggled(self) -> Self {
        match self {
            Direction::Forward => Direction::Backward,
            Direction::Backward => Direction::Forward,
        }
    }

    fn start_value(self) -> f32 {
        match self {
            Direction::Forward => 0.0,
            Direction::Backward => 1.0,
        }
    }

    fn end_value(self) -> f32 {
        match self {
            Direction::Forward => 1.0,
            Direction::Backward => 0.0,
        }
    }
}

struct DemoUi {
    runtime: UiRuntime,
    cards: Vec<CardUi>,
    status_label: WidgetId,
    active_label: WidgetId,
    font_atlas: SharedFontAtlas,
}

impl DemoUi {
    fn new(definitions: &'static [CardDefinition]) -> Self {
        let mut root_style = PanelStyle::default();
        root_style.background = Some(Color32::from_rgb(16, 18, 30));
        root_style.border_color = None;
        root_style.corner_radii = CornerRadii::same(0.0);
        root_style.shadow = None;

        let mut root = Panel::with_style(root_style);
        root.set_padding(32.0);
        root.set_spacing(28.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 36.0;
        title_style.color = Color32::from_rgb(230, 236, 255);
        root.push(Text::new("UI 动画素材实验室", title_style));

        let mut subtitle_style = LabelStyle::default();
        subtitle_style.background = None;
        subtitle_style.text_color = Color32::from_rgb(180, 190, 212);
        subtitle_style.font_size = 18.0;
        subtitle_style.padding = Vec2::new(0.0, 4.0);
        root.push(Label::with_style(
            "探索缓动曲线与时间特效，点击卡片即可触发动画。",
            subtitle_style,
        ));

        let mut nav = WrapBox::new();
        nav.set_padding(Vec2::new(0.0, 0.0));
        nav.set_spacing(Vec2::new(12.0, 12.0));
        for category in CATEGORY_ORDER {
            let mut nav_style = LabelStyle::default();
            nav_style.font_size = 15.0;
            nav_style.padding = Vec2::new(14.0, 6.0);
            nav_style.corner_radii = CornerRadii::same(18.0);
            nav_style.text_color = Color32::from_rgb(220, 228, 255);
            let accent = category.accent_hint();
            nav_style.background = Some(blend_with_accent(
                Color32::from_rgb(28, 30, 44),
                accent,
                0.4,
            ));
            nav_style.border_color = Some(accent.with_alpha(120));
            nav_style.border_width = 1.0;
            nav.push(Label::with_style(category.nav_label(), nav_style));
        }
        root.add_child(Box::new(nav));

        let mut status_style = LabelStyle::default();
        status_style.background = Some(Color32::from_rgb(26, 28, 46));
        status_style.text_color = Color32::from_rgb(206, 212, 234);
        status_style.font_size = 16.0;
        status_style.padding = Vec2::new(12.0, 10.0);
        status_style.corner_radii = CornerRadii::same(12.0);
        let status_label = root.push(Label::with_style(
            "点击卡片播放动画，或欣赏下方循环示例。",
            status_style,
        ));

        let mut active_style = LabelStyle::default();
        active_style.background = None;
        active_style.text_color = Color32::from_rgb(188, 198, 224);
        active_style.font_size = 16.0;
        active_style.padding = Vec2::new(0.0, 0.0);
        let active_label = root.push(Label::with_style("当前动画：<未选择>", active_style));

        let mut cards = Vec::new();
        for category in CATEGORY_ORDER {
            let mut section_style = TextStyle::default();
            section_style.font_size = 24.0;
            section_style.color = Color32::from_rgb(215, 224, 250);
            root.push(Text::new(category.section_title(), section_style));

            let mut wrap = WrapBox::new();
            wrap.set_padding(Vec2::new(4.0, 4.0));
            wrap.set_spacing(Vec2::new(20.0, 20.0));

            for (index, definition) in definitions.iter().enumerate() {
                if definition.category != category {
                    continue;
                }
                let (card_widget, card_ui) = Self::make_card(index, definition);
                wrap.add_child(card_widget);
                cards.push(card_ui);
            }

            root.add_child(Box::new(wrap));
        }

        let runtime = UiRuntime::new(eui::UiScene::new(root));
        let font_atlas = runtime.font_atlas();

        Self {
            runtime,
            cards,
            status_label,
            active_label,
            font_atlas,
        }
    }

    fn font_atlas(&self) -> SharedFontAtlas {
        self.font_atlas.clone()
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

    fn process_events(&mut self, frame: &UiFrame) -> DemoActions {
        let mut actions = DemoActions::default();
        for (id, event) in &frame.button_events {
            if !matches!(event, ButtonEvent::Clicked) {
                continue;
            }
            if let Some(card) = self.cards.iter().find(|card| card.play_button == *id) {
                actions.triggered_cards.push(card.index);
            }
        }
        actions
    }

    fn set_card_progress(&mut self, index: usize, progress: f32, accent: Color32) {
        if let Some(card) = self.cards.get(index) {
            self.with_widget_mut(card.progress_bar, |widget| {
                if let Some(bar) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                    bar.set_value(progress);
                }
            });
            self.with_widget_mut(card.progress_label, |widget| {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(format!("进度 {:>3}%", (progress * 100.0).round()));
                    let style = label.style_mut();
                    style.text_color = accent;
                }
            });
        }
    }

    fn set_card_button_label(&mut self, index: usize, text: &str) {
        if let Some(card) = self.cards.get(index) {
            self.with_widget_mut(card.play_button, |widget| {
                if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                    if button.label() != text {
                        button.set_label(text);
                    }
                }
            });
        }
    }

    fn set_card_visual(
        &mut self,
        index: usize,
        state: CardVisualState,
        accent: Color32,
        looping: bool,
    ) {
        if let Some(card) = self.cards.get(index) {
            self.with_widget_mut(card.panel_id, |widget| {
                if let Some(panel) = widget.as_any_mut().downcast_mut::<Panel>() {
                    let style = panel.style_mut();
                    let base_bg = Color32::from_rgb(28, 30, 46);
                    let idle_border = Color32::from_rgb(48, 52, 70);
                    match state {
                        CardVisualState::Idle => {
                            style.background = Some(base_bg);
                            style.border_color = Some(idle_border);
                            style.border_width = 1.0;
                            style.shadow = Some(card_shadow(110));
                        }
                        CardVisualState::Playing => {
                            let weight = if looping { 0.36 } else { 0.28 };
                            style.background = Some(blend_with_accent(base_bg, accent, weight));
                            style.border_color = Some(accent.with_alpha(210));
                            style.border_width = 2.0;
                            style.shadow = Some(card_shadow(150));
                        }
                        CardVisualState::Finished => {
                            style.background = Some(blend_with_accent(base_bg, accent, 0.18));
                            style.border_color = Some(accent.with_alpha(170));
                            style.border_width = 1.5;
                            style.shadow = Some(card_shadow(130));
                        }
                    }
                }
            });
        }
    }

    fn set_status(&mut self, text: &str) {
        self.with_widget_mut(self.status_label, |widget| {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(text.to_string());
            }
        });
    }

    fn set_active_card(&mut self, info: Option<(&'static str, &'static str)>) {
        let message = if let Some((title, subtitle)) = info {
            format!("当前动画：{title} · {subtitle}")
        } else {
            "当前动画：<未选择>".to_string()
        };
        self.with_widget_mut(self.active_label, |widget| {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(message.clone());
            }
        });
    }

    fn with_widget_mut<F>(&mut self, id: WidgetId, mut f: F)
    where
        F: FnMut(&mut dyn Widget),
    {
        let root = self.runtime.scene_mut().root_mut();
        visit_widget_mut(root as &mut dyn Widget, id, &mut f);
    }

    fn make_card(index: usize, definition: &CardDefinition) -> (Box<dyn Widget>, CardUi) {
        let mut panel_style = PanelStyle::default();
        panel_style.background = Some(Color32::from_rgb(28, 30, 46));
        panel_style.border_color = Some(Color32::from_rgb(48, 52, 70));
        panel_style.corner_radii = CornerRadii::same(20.0);
        panel_style.shadow = Some(card_shadow(120));
        panel_style.border_width = 1.0;

        let mut panel = Panel::with_style(panel_style);
        panel.set_padding(22.0);
        panel.set_spacing(14.0);

        let mut badge_style = LabelStyle::default();
        badge_style.padding = Vec2::new(12.0, 4.0);
        badge_style.background = Some(blend_with_accent(
            Color32::from_rgb(30, 32, 44),
            definition.accent,
            0.4,
        ));
        badge_style.text_color = definition.accent;
        badge_style.font_size = 15.0;
        badge_style.corner_radii = CornerRadii::same(14.0);
        badge_style.border_color = Some(definition.accent.with_alpha(140));
        badge_style.border_width = 1.0;
        panel.push(Label::with_style(definition.subtitle, badge_style));

        let mut title_style = TextStyle::default();
        title_style.font_size = 24.0;
        title_style.color = Color32::from_rgb(226, 232, 255);
        panel.push(Text::new(definition.title, title_style));

        let mut desc_style = LabelStyle::default();
        desc_style.background = None;
        desc_style.text_color = Color32::from_rgb(182, 192, 216);
        desc_style.font_size = 15.5;
        desc_style.padding = Vec2::new(0.0, 0.0);
        panel.push(Label::with_style(definition.description, desc_style));

        let mut progress_style = ProgressBarStyle::default();
        progress_style.background = Color32::from_rgb(36, 38, 52);
        progress_style.fill_color = definition.accent;
        progress_style.border_color = Some(Color32::from_rgb(48, 50, 64));
        progress_style.border_width = 1.0;
        progress_style.show_value = false;
        progress_style.preferred_size = Vec2::new(220.0, 12.0);
        let progress_bar = panel.push(ProgressBar::with_style(0.0, 1.0, progress_style));

        let mut progress_label_style = LabelStyle::default();
        progress_label_style.background = None;
        progress_label_style.text_color = definition.accent;
        progress_label_style.font_size = 15.0;
        progress_label_style.padding = Vec2::new(0.0, 0.0);
        let progress_label = panel.push(Label::with_style("进度   0%", progress_label_style));

        let button_style = accent_button_style(definition.accent);
        let play_button = panel.push(Button::new("播放").with_style(button_style));

        let panel_id = panel.id();

        let mut card_box = SizeBox::new();
        card_box.set_padding(Vec2::splat(0.0));
        card_box.set_min_width(Some(260.0));
        card_box.set_max_width(Some(260.0));
        card_box.set_min_height(Some(220.0));
        card_box.set_child(Box::new(panel));

        let card_ui = CardUi {
            index,
            panel_id,
            play_button,
            progress_bar,
            progress_label,
            accent: definition.accent,
        };

        (Box::new(card_box), card_ui)
    }
}

#[derive(Default)]
struct DemoActions {
    triggered_cards: Vec<usize>,
}

struct CardUi {
    index: usize,
    panel_id: WidgetId,
    play_button: WidgetId,
    progress_bar: WidgetId,
    progress_label: WidgetId,
    accent: Color32,
}

#[derive(Clone, Copy)]
enum CardVisualState {
    Idle,
    Playing,
    Finished,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Category {
    Linear,
    Easing,
    TimeFx,
}

impl Category {
    fn section_title(self) -> &'static str {
        match self {
            Category::Linear => "线性时间 · Linear Time",
            Category::Easing => "缓动函数 · Easing Curves",
            Category::TimeFx => "循环与特效 · Loop & Time Effects",
        }
    }

    fn nav_label(self) -> &'static str {
        match self {
            Category::Linear => "TIME",
            Category::Easing => "CURVES",
            Category::TimeFx => "EFFECTS",
        }
    }

    fn accent_hint(self) -> Color32 {
        match self {
            Category::Linear => Color32::from_rgb(110, 168, 255),
            Category::Easing => Color32::from_rgb(172, 142, 255),
            Category::TimeFx => Color32::from_rgb(255, 188, 140),
        }
    }
}

const CATEGORY_ORDER: [Category; 3] = [Category::Linear, Category::Easing, Category::TimeFx];

#[derive(Clone, Copy)]
struct CardDefinition {
    category: Category,
    title: &'static str,
    subtitle: &'static str,
    description: &'static str,
    curve_key: &'static str,
    accent: Color32,
    duration: f32,
    auto_start: bool,
    loop_restart: bool,
    ping_pong: bool,
}

const CARD_DEFINITIONS: &[CardDefinition] = &[
    CardDefinition {
        category: Category::Linear,
        title: "线性时间轴",
        subtitle: "Linear Time",
        description: "匀速推进的基础曲线，用于和其它缓动做对照。",
        curve_key: "linear",
        accent: Color32::from_rgb(96, 164, 255),
        duration: 1.2,
        auto_start: false,
        loop_restart: false,
        ping_pong: false,
    },
    CardDefinition {
        category: Category::Easing,
        title: "柔和起落",
        subtitle: "Ease In Out Sine",
        description: "平滑的正弦缓动，适合背景元素的轻微运动。",
        curve_key: "ease_in_out_sine",
        accent: Color32::from_rgb(120, 208, 255),
        duration: 1.3,
        auto_start: false,
        loop_restart: false,
        ping_pong: false,
    },
    CardDefinition {
        category: Category::Easing,
        title: "加速离场",
        subtitle: "Ease Out Cubic",
        description: "快速脱离起点，末段逐渐放缓，常用于面板收起。",
        curve_key: "ease_out_cubic",
        accent: Color32::from_rgb(142, 180, 255),
        duration: 1.1,
        auto_start: false,
        loop_restart: false,
        ping_pong: false,
    },
    CardDefinition {
        category: Category::Easing,
        title: "顺滑进出",
        subtitle: "Ease In Out Quint",
        description: "两端极致的缓入缓出，营造沉稳而高阶的过渡。",
        curve_key: "ease_in_out_quint",
        accent: Color32::from_rgb(200, 152, 255),
        duration: 1.35,
        auto_start: false,
        loop_restart: false,
        ping_pong: false,
    },
    CardDefinition {
        category: Category::Easing,
        title: "俏皮回弹",
        subtitle: "Ease Out Back",
        description: "略微越界后回落，赋予按钮与标签充满活力的张力。",
        curve_key: "ease_out_back",
        accent: Color32::from_rgb(255, 184, 138),
        duration: 1.25,
        auto_start: false,
        loop_restart: false,
        ping_pong: false,
    },
    CardDefinition {
        category: Category::Easing,
        title: "弹跳落地",
        subtitle: "Ease Out Bounce",
        description: "多次回弹的落地效果，强调重量与动感。",
        curve_key: "ease_out_bounce",
        accent: Color32::from_rgb(255, 150, 180),
        duration: 1.5,
        auto_start: false,
        loop_restart: false,
        ping_pong: false,
    },
    CardDefinition {
        category: Category::Easing,
        title: "弹性拉伸",
        subtitle: "Ease In Out Elastic",
        description: "富有张力的弹性曲线，适合焦点元素的显隐。",
        curve_key: "ease_in_out_elastic",
        accent: Color32::from_rgb(132, 240, 210),
        duration: 1.8,
        auto_start: false,
        loop_restart: false,
        ping_pong: false,
    },
    CardDefinition {
        category: Category::TimeFx,
        title: "简洁循环",
        subtitle: "Loop (Ease In Out)",
        description: "双向往返的节奏，可为导航指示器注入持续生命力。",
        curve_key: "ease_in_out",
        accent: Color32::from_rgb(252, 188, 132),
        duration: 2.4,
        auto_start: true,
        loop_restart: true,
        ping_pong: true,
    },
    CardDefinition {
        category: Category::TimeFx,
        title: "Ping-Pong 摆动",
        subtitle: "Ping Pong Loop",
        description: "来回摇摆的呼吸感，适合强调悬浮提示与提醒。",
        curve_key: "ease_in_out_quart",
        accent: Color32::from_rgb(255, 164, 200),
        duration: 2.2,
        auto_start: true,
        loop_restart: true,
        ping_pong: true,
    },
    CardDefinition {
        category: Category::TimeFx,
        title: "时间位移",
        subtitle: "Time Displace",
        description: "缩短周期的循环，让同一元素呈现错位节奏。",
        curve_key: "ease_out_cubic",
        accent: Color32::from_rgb(160, 204, 255),
        duration: 0.9,
        auto_start: true,
        loop_restart: true,
        ping_pong: false,
    },
    CardDefinition {
        category: Category::TimeFx,
        title: "扭曲时间",
        subtitle: "Warped Timeline",
        description: "以弹性曲线持续循环，营造富有韵律的高光动画。",
        curve_key: "ease_in_out_elastic",
        accent: Color32::from_rgb(120, 242, 200),
        duration: 2.8,
        auto_start: true,
        loop_restart: true,
        ping_pong: false,
    },
];

fn visit_widget_mut(
    widget: &mut dyn Widget,
    target: WidgetId,
    f: &mut dyn FnMut(&mut dyn Widget),
) -> bool {
    if widget.id() == target {
        f(widget);
        return true;
    }

    if let Some(panel) = widget.as_any_mut().downcast_mut::<Panel>() {
        for child in panel.children_mut() {
            if visit_widget_mut(child.as_mut(), target, f) {
                return true;
            }
        }
    }
    if let Some(wrap) = widget.as_any_mut().downcast_mut::<WrapBox>() {
        for child in wrap.children_mut() {
            if visit_widget_mut(child.as_mut(), target, f) {
                return true;
            }
        }
    }
    if let Some(size_box) = widget.as_any_mut().downcast_mut::<SizeBox>() {
        if let Some(child) = size_box.child_mut() {
            if visit_widget_mut(child.as_mut(), target, f) {
                return true;
            }
        }
    }
    false
}

fn blend_with_accent(base: Color32, accent: Color32, amount: f32) -> Color32 {
    let mut hsv = Hsva::from(base);
    let accent_hsv = Hsva::from(accent);
    let amount = amount.clamp(0.0, 1.0);
    hsv.h = accent_hsv.h;
    hsv.s = hsv.s * (1.0 - amount) + accent_hsv.s * amount;
    hsv.v = hsv.v * (1.0 - amount) + accent_hsv.v * amount;
    hsv.a = 1.0;
    Color32::from(hsv)
}

fn card_shadow(strength: u8) -> Shadow {
    eui::Shadow {
        offset: Vec2::new(0.0, 18.0),
        spread: 0.0,
        blur: 44.0,
        color: Color32::from_rgba_unmultiplied(12, 16, 30, strength),
    }
}

fn accent_button_style(accent: Color32) -> ButtonStyle {
    let base = Color32::from_rgb(34, 38, 60);
    let mut style = ButtonStyle::default();
    style.normal = ButtonVisual::new(
        blend_with_accent(base, accent, 0.55),
        Color32::white(),
        Some(accent.with_alpha(90)),
    );
    style.hover = ButtonVisual::new(
        blend_with_accent(base, accent, 0.65),
        Color32::white(),
        Some(accent.with_alpha(120)),
    );
    style.focus = ButtonVisual::new(
        blend_with_accent(base, accent, 0.7),
        Color32::white(),
        Some(accent.with_alpha(140)),
    );
    style.pressed = ButtonVisual::new(
        blend_with_accent(base, accent, 0.78),
        Color32::white(),
        Some(accent.with_alpha(160)),
    );
    style.disabled = ButtonVisual::new(
        Color32::from_rgb(70, 76, 92),
        Color32::from_rgb(168, 176, 192),
        Some(Color32::from_rgb(80, 86, 100)),
    );
    style.padding = Vec2::new(18.0, 10.0);
    style.font_size = 16.0;
    style.min_size = Vec2::new(0.0, 38.0);
    style.corner_radii = CornerRadii::same(14.0);
    style.border_width = 0.0;
    style.shadow = None;
    style
}

fn map_cursor_icon(icon: CursorIcon) -> WinitCursorIcon {
    match icon {
        CursorIcon::Default => WinitCursorIcon::Default,
        CursorIcon::EwResize => WinitCursorIcon::EwResize,
        CursorIcon::NsResize => WinitCursorIcon::NsResize,
        CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
