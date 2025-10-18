use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use animation::{AnimTarget, Animation, AnimationDatabase, AnimationEvent, Animator, Easing};
use eui::{
    Button, ButtonEvent, ButtonStyle, ButtonVisual, CursorIcon, HBox, Label, Panel, PanelStyle,
    ProgressBar, ProgressBarStyle, Shadow, SharedFontAtlas, StrokeStyle, UiFrame, UiRuntime,
    Widget, WidgetId, WrapBox,
};
use input::{InputFrame, InputManager, UiInputFrame};
use log::error;
use math::{Color32, CornerRadii, Hsva, Rect, UiMesh, Vec2};
use render::core::context::RenderContext;
use render::ui::UiRenderer;
use uuid::Uuid;
use wgpu::{SurfaceConfiguration, SurfaceError, SurfaceTargetUnsafe};
use winit::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{CursorIcon as WinitCursorIcon, Window, WindowAttributes},
};

const ANIMATION_DURATION: f32 = 1.35;

struct CardPreset {
    title: &'static str,
    subtitle: &'static str,
    key: &'static str,
    accent: Color32,
}

const CARD_PRESETS: &[CardPreset] = &[
    CardPreset {
        title: "Linear Flow",
        subtitle: "Linear time",
        key: "linear",
        accent: Color32::from_rgb(94, 141, 255),
    },
    CardPreset {
        title: "Ease",
        subtitle: "CSS ease",
        key: "ease",
        accent: Color32::from_rgb(126, 213, 255),
    },
    CardPreset {
        title: "Ease In Quad",
        subtitle: "加速起步",
        key: "ease_in_quad",
        accent: Color32::from_rgb(185, 142, 255),
    },
    CardPreset {
        title: "Ease Out Cubic",
        subtitle: "柔和落地",
        key: "ease_out_cubic",
        accent: Color32::from_rgb(255, 174, 122),
    },
    CardPreset {
        title: "Ease InOut Quint",
        subtitle: "丝滑进出",
        key: "ease_in_out_quint",
        accent: Color32::from_rgb(255, 126, 196),
    },
    CardPreset {
        title: "Ease In Sine",
        subtitle: "柔软起步",
        key: "ease_in_sine",
        accent: Color32::from_rgb(118, 214, 255),
    },
    CardPreset {
        title: "Ease Out Sine",
        subtitle: "顺势停靠",
        key: "ease_out_sine",
        accent: Color32::from_rgb(246, 196, 130),
    },
    CardPreset {
        title: "Ease InOut Circ",
        subtitle: "圆滑加减速",
        key: "ease_in_out_circ",
        accent: Color32::from_rgb(114, 214, 184),
    },
    CardPreset {
        title: "Back Overshoot",
        subtitle: "冲出边界",
        key: "ease_out_back",
        accent: Color32::from_rgb(255, 138, 176),
    },
    CardPreset {
        title: "Elastic Spring",
        subtitle: "弹性震荡",
        key: "ease_in_out_elastic",
        accent: Color32::from_rgb(146, 188, 255),
    },
    CardPreset {
        title: "Bounce Finale",
        subtitle: "多段弹跳",
        key: "ease_out_bounce",
        accent: Color32::from_rgb(255, 192, 132),
    },
    CardPreset {
        title: "Expo Burst",
        subtitle: "指数爆发",
        key: "ease_in_out_expo",
        accent: Color32::from_rgb(255, 152, 138),
    },
];

struct CardSectionDefinition {
    title: &'static str,
    subtitle: &'static str,
    items: &'static [usize],
}

const CARD_SECTIONS: &[CardSectionDefinition] = &[
    CardSectionDefinition {
        title: "线性时间",
        subtitle: "Linear Time",
        items: &[0],
    },
    CardSectionDefinition {
        title: "缓动函数",
        subtitle: "Easing Functions",
        items: &[1, 2, 3, 4, 5, 6, 7],
    },
    CardSectionDefinition {
        title: "时间特效",
        subtitle: "Time Effects",
        items: &[8, 9, 10, 11],
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LoopMode {
    Once,
    Loop,
    PingPong,
}

impl LoopMode {
    fn label(self) -> &'static str {
        match self {
            LoopMode::Once => "单次",
            LoopMode::Loop => "循环",
            LoopMode::PingPong => "往复",
        }
    }

    fn description(self) -> &'static str {
        match self {
            LoopMode::Once => "播放一次后停止",
            LoopMode::Loop => "结束后自动重新开始",
            LoopMode::PingPong => "在正向与反向之间往返",
        }
    }
}

struct LoopOption {
    mode: LoopMode,
    label: &'static str,
    description: &'static str,
}

const LOOP_OPTIONS: &[LoopOption] = &[
    LoopOption {
        mode: LoopMode::Once,
        label: "单次",
        description: LoopMode::Once.description(),
    },
    LoopOption {
        mode: LoopMode::Loop,
        label: "循环",
        description: LoopMode::Loop.description(),
    },
    LoopOption {
        mode: LoopMode::PingPong,
        label: "往复",
        description: LoopMode::PingPong.description(),
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PlayDirection {
    Forward,
    Backward,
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

#[derive(Default)]
struct AnimatedShared {
    progress: f32,
}

#[derive(Default)]
struct UiActions {
    start_animation: bool,
    selected_preset: Option<usize>,
    loop_mode: Option<LoopMode>,
}

struct CardSection {
    container_panel: WidgetId,
    wrap_id: WidgetId,
    cards: Vec<CardEntry>,
}

struct CardEntry {
    button_id: WidgetId,
    preset_index: usize,
    accent: Color32,
}
fn easing_for_key(name: &str) -> Easing {
    match name {
        "linear" => Easing::Linear,
        "ease" => Easing::Ease,
        "ease_in_quad" => Easing::QuadIn,
        "ease_out_cubic" => Easing::CubicOut,
        "ease_in_out_quint" => Easing::QuintInOut,
        "ease_in_sine" => Easing::SineIn,
        "ease_out_sine" => Easing::SineOut,
        "ease_in_out_circ" => Easing::CircInOut,
        "ease_out_back" => Easing::BackOut,
        "ease_in_out_elastic" => Easing::ElasticInOut,
        "ease_out_bounce" => Easing::BounceOut,
        "ease_in_out_expo" => Easing::ExpoInOut,
        other => {
            error!("使用默认缓动替换未知曲线 {other}");
            Easing::Ease
        }
    }
}

fn tone(color: Color32, saturation_mul: f32, value_mul: f32) -> Color32 {
    let mut hsv: Hsva = color.into();
    hsv.s = (hsv.s * saturation_mul).clamp(0.0, 1.0);
    hsv.v = (hsv.v * value_mul).clamp(0.0, 1.0);
    Color32::from(hsv)
}

struct PreviewBuild {
    panel: Panel,
    curve_label: WidgetId,
    preview_canvas: WidgetId,
    progress_bar: WidgetId,
    progress_label: WidgetId,
    value_label: WidgetId,
    status_label: WidgetId,
    play_button: WidgetId,
    controls_row: WidgetId,
    loop_wrap: WidgetId,
    loop_buttons: Vec<(WidgetId, LoopMode)>,
}

struct SectionsBuild {
    panel: Panel,
    sections: Vec<CardSection>,
}

struct AnimationUi {
    runtime: UiRuntime,
    layout_row: WidgetId,
    sections_panel: WidgetId,
    preview_panel: WidgetId,
    curve_label: WidgetId,
    preview_canvas: WidgetId,
    progress_bar: WidgetId,
    progress_label: WidgetId,
    value_label: WidgetId,
    status_label: WidgetId,
    play_button: WidgetId,
    controls_row: WidgetId,
    loop_wrap: WidgetId,
    loop_buttons: Vec<(WidgetId, LoopMode)>,
    card_sections: Vec<CardSection>,
    selected_preset: usize,
    active_accent: Color32,
}

impl AnimationUi {
    fn new(initial_index: usize) -> Self {
        let mut root_style = PanelStyle::default();
        root_style.background = Some(Color32::from_rgb(18, 22, 34));
        root_style.corner_radii = CornerRadii::same(32.0);
        root_style.border_color = Some(Color32::from_rgba_unmultiplied(60, 70, 96, 180));
        root_style.border_width = 1.0;
        root_style.shadow = Some(Shadow {
            offset: Vec2::new(0.0, 18.0),
            spread: 0.0,
            blur: 36.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, 160),
        });
        let mut root = Panel::with_style(root_style);
        root.set_padding(32.0);
        root.set_spacing(24.0);

        let mut title = Label::new("UI 动画实验室");
        {
            let style = title.style_mut();
            style.font_size = 36.0;
            style.text_color = Color32::from_rgb(226, 232, 255);
            style.padding = Vec2::new(0.0, 0.0);
        }
        root.push(title);

        let mut subtitle = Label::new("探索时间曲线与动效节奏");
        {
            let style = subtitle.style_mut();
            style.font_size = 18.0;
            style.text_color = Color32::from_rgb(164, 176, 206);
            style.padding = Vec2::new(0.0, 0.0);
        }
        root.push(subtitle);

        let mut tabs = WrapBox::new();
        tabs.set_spacing(Vec2::new(18.0, 10.0));
        let categories = [
            ("TRANSFORMS", false),
            ("GRADIENTS", false),
            ("TIME", true),
            ("MASKS", false),
            ("PATTERNS", false),
            ("DISTORTIONS", false),
            ("UTILITIES", false),
            ("APPLICATIONS", false),
        ];
        for (label, active) in categories {
            let mut tab = Label::new(label);
            let style = tab.style_mut();
            style.font_size = 15.0;
            style.padding = Vec2::new(10.0, 6.0);
            if active {
                style.text_color = Color32::from_rgb(236, 240, 255);
                style.background = Some(Color32::from_rgb(52, 86, 196));
                style.border_color = Some(Color32::from_rgba_unmultiplied(82, 122, 236, 200));
            } else {
                style.text_color = Color32::from_rgb(128, 140, 170);
                style.background = Some(Color32::from_rgb(24, 28, 40));
                style.border_color = Some(Color32::from_rgba_unmultiplied(54, 62, 90, 160));
            }
            style.border_width = 1.0;
            style.min_size = Some(Vec2::new(0.0, 0.0));
            tabs.push(tab);
        }
        root.add_child(Box::new(tabs));

        let mut layout_row = HBox::new();
        layout_row.set_spacing(24.0);

        let SectionsBuild {
            panel: sections_panel_widget,
            sections: card_sections,
        } = build_sections_panel(initial_index);
        let sections_panel = layout_row.add_child(Box::new(sections_panel_widget));

        let initial_accent = CARD_PRESETS
            .get(initial_index)
            .map(|preset| preset.accent)
            .unwrap_or_else(|| Color32::from_rgb(94, 141, 255));
        let PreviewBuild {
            panel: preview_panel_widget,
            curve_label,
            preview_canvas,
            progress_bar,
            progress_label,
            value_label,
            status_label,
            play_button,
            controls_row,
            loop_wrap,
            loop_buttons,
        } = build_preview_panel(initial_accent);
        let preview_panel = layout_row.add_child(Box::new(preview_panel_widget));

        let layout_row_id = root.add_child(Box::new(layout_row));

        let runtime = UiRuntime::new(eui::UiScene::new(root));

        let mut ui = Self {
            runtime,
            layout_row: layout_row_id,
            sections_panel,
            preview_panel,
            curve_label,
            preview_canvas,
            progress_bar,
            progress_label,
            value_label,
            status_label,
            play_button,
            controls_row,
            loop_wrap,
            loop_buttons,
            card_sections,
            selected_preset: initial_index,
            active_accent: initial_accent,
        };

        ui.update_card_styles();
        ui.set_loop_mode(LoopMode::Once);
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
                continue;
            }
            if let Some(mode) = self
                .loop_buttons
                .iter()
                .find(|(button_id, _)| button_id == id)
                .map(|(_, mode)| *mode)
            {
                actions.loop_mode = Some(mode);
                continue;
            }
            if let Some(index) = self
                .card_sections
                .iter()
                .flat_map(|section| section.cards.iter())
                .find(|card| card.button_id == *id)
                .map(|card| card.preset_index)
            {
                actions.selected_preset = Some(index);
            }
        }
        actions
    }

    fn set_active_preset(&mut self, index: usize) {
        if self.selected_preset == index {
            return;
        }
        self.selected_preset = index;
        self.active_accent = CARD_PRESETS
            .get(index)
            .map(|preset| preset.accent)
            .unwrap_or(self.active_accent);
        self.update_card_styles();
        self.set_preview_accent(self.active_accent);
    }

    fn update_card_styles(&mut self) {
        self.with_sections_panel_mut(|sections| {
            for section in &self.card_sections {
                if let Some(section_widget) = sections.child_mut(section.container_panel) {
                    if let Some(section_panel) = section_widget.as_any_mut().downcast_mut::<Panel>()
                    {
                        if let Some(wrap_widget) = section_panel.child_mut(section.wrap_id) {
                            if let Some(wrap) = wrap_widget.as_any_mut().downcast_mut::<WrapBox>() {
                                for card in &section.cards {
                                    if let Some(widget) = wrap.child_mut(card.button_id) {
                                        if let Some(button) =
                                            widget.as_any_mut().downcast_mut::<Button>()
                                        {
                                            let selected =
                                                card.preset_index == self.selected_preset;
                                            *button.style_mut() =
                                                card_button_style(card.accent, selected);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    fn set_progress(&mut self, linear: f32, eased: f32) {
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.progress_bar) {
                if let Some(bar) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                    bar.set_value(eased);
                    let style = bar.style_mut();
                    style.fill_color = tone(self.active_accent, 0.9, 1.0);
                    style.border_color = Some(tone(self.active_accent, 0.5, 0.6));
                }
            }
            if let Some(widget) = panel.child_mut(self.progress_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(format!("时间进度 · {:>5.1}%", linear * 100.0));
                }
            }
            if let Some(widget) = panel.child_mut(self.value_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(format!("曲线输出 · {:>5.3}", eased));
                }
            }
        });
    }

    fn set_status(&mut self, text: &str) {
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.status_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(text);
                }
            }
        });
    }

    fn set_status_background(&mut self, color: Option<Color32>) {
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.status_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    let style = label.style_mut();
                    style.background = color;
                    style.border_color = color.map(|c| tone(c, 0.7, 1.1));
                }
            }
        });
    }

    fn set_play_button_label(&mut self, text: &str) {
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.controls_row) {
                if let Some(row) = widget.as_any_mut().downcast_mut::<HBox>() {
                    if let Some(button_widget) = row.child_mut(self.play_button) {
                        if let Some(button) = button_widget.as_any_mut().downcast_mut::<Button>() {
                            button.set_label(text);
                        }
                    }
                }
            }
        });
    }

    fn set_loop_mode(&mut self, mode: LoopMode) {
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.controls_row) {
                if let Some(row) = widget.as_any_mut().downcast_mut::<HBox>() {
                    if let Some(wrap_widget) = row.child_mut(self.loop_wrap) {
                        if let Some(wrap) = wrap_widget.as_any_mut().downcast_mut::<WrapBox>() {
                            for (button_id, option) in &self.loop_buttons {
                                if let Some(button_widget) = wrap.child_mut(*button_id) {
                                    if let Some(button) =
                                        button_widget.as_any_mut().downcast_mut::<Button>()
                                    {
                                        let active = *option == mode;
                                        *button.style_mut() = loop_button_style(*option, active);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    fn set_curve_caption(&mut self, title: &str, subtitle: &str) {
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.curve_label) {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(format!("缓动曲线 · {} · {}", title, subtitle));
                }
            }
        });
    }

    fn set_preview_curve(&mut self, samples: Vec<Vec2>) {
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.preview_canvas) {
                if let Some(canvas) = widget.as_any_mut().downcast_mut::<PreviewCanvas>() {
                    canvas.set_samples(samples);
                }
            }
        });
    }

    fn set_preview_motion(&mut self, linear: f32, eased: f32, direction: PlayDirection) {
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.preview_canvas) {
                if let Some(canvas) = widget.as_any_mut().downcast_mut::<PreviewCanvas>() {
                    canvas.set_motion(linear, eased, direction);
                }
            }
        });
    }

    fn set_preview_accent(&mut self, color: Color32) {
        self.active_accent = color;
        self.with_preview_panel_mut(|panel| {
            if let Some(widget) = panel.child_mut(self.preview_canvas) {
                if let Some(canvas) = widget.as_any_mut().downcast_mut::<PreviewCanvas>() {
                    canvas.set_accent(color);
                }
            }
        });
    }

    fn active_accent(&self) -> Color32 {
        self.active_accent
    }

    fn with_sections_panel_mut<F: FnOnce(&mut Panel)>(&mut self, mut f: F) {
        self.with_layout_row_mut(|row| {
            if let Some(widget) = row.child_mut(self.sections_panel) {
                if let Some(panel) = widget.as_any_mut().downcast_mut::<Panel>() {
                    f(panel);
                }
            }
        });
    }

    fn with_preview_panel_mut<F: FnOnce(&mut Panel)>(&mut self, mut f: F) {
        self.with_layout_row_mut(|row| {
            if let Some(widget) = row.child_mut(self.preview_panel) {
                if let Some(panel) = widget.as_any_mut().downcast_mut::<Panel>() {
                    f(panel);
                }
            }
        });
    }

    fn with_layout_row_mut<F: FnOnce(&mut HBox)>(&mut self, mut f: F) {
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.layout_row)
        {
            if let Some(row) = widget.as_any_mut().downcast_mut::<HBox>() {
                f(row);
            }
        }
    }
}

struct PreviewCanvas {
    id: WidgetId,
    bounds: Rect,
    dirty: bool,
    samples: Vec<Vec2>,
    progress: f32,
    value: f32,
    direction: PlayDirection,
    accent: Color32,
}

impl PreviewCanvas {
    fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            samples: vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)],
            progress: 0.0,
            value: 0.0,
            direction: PlayDirection::Forward,
            accent: Color32::from_rgb(94, 141, 255),
        }
    }

    fn set_samples(&mut self, samples: Vec<Vec2>) {
        if samples.is_empty() {
            return;
        }
        self.samples = samples;
        self.dirty = true;
    }

    fn set_motion(&mut self, progress: f32, value: f32, direction: PlayDirection) {
        self.progress = progress.clamp(0.0, 1.0);
        self.value = value.clamp(0.0, 1.0);
        self.direction = direction;
        self.dirty = true;
    }

    fn set_accent(&mut self, accent: Color32) {
        self.accent = accent;
        self.dirty = true;
    }
}

impl Widget for PreviewCanvas {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(440.0, 280.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.preferred_size().x.min(max_size.x),
            self.preferred_size().y.min(max_size.y),
        );
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut eui::Renderer) {
        let shadow = Shadow {
            offset: Vec2::new(0.0, 12.0),
            spread: 0.0,
            blur: 24.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
        };
        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            CornerRadii::same(24.0),
            Some(Color32::from_rgb(24, 28, 46)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(58, 66, 102, 220),
                1.0,
            )),
            Some(shadow),
        );

        let graph_rect = Rect::from_min_max(
            Vec2::new(self.bounds.min.x + 28.0, self.bounds.min.y + 28.0),
            Vec2::new(self.bounds.max.x - 28.0, self.bounds.max.y - 52.0),
        );
        renderer.draw_rounded_rect(
            graph_rect,
            CornerRadii::same(16.0),
            Some(Color32::from_rgb(18, 22, 34)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(54, 64, 94, 180),
                1.0,
            )),
        );

        let grid_color = Color32::from_rgba_unmultiplied(90, 100, 130, 60);
        for i in 0..=4 {
            let y = graph_rect.min.y + graph_rect.height() * (i as f32 / 4.0);
            let line = Rect::from_min_max(
                Vec2::new(graph_rect.min.x, y),
                Vec2::new(graph_rect.max.x, y + 1.0),
            );
            renderer.draw_rect(line, Some(grid_color), None);
        }
        for i in 0..=4 {
            let x = graph_rect.min.x + graph_rect.width() * (i as f32 / 4.0);
            let line = Rect::from_min_max(
                Vec2::new(x, graph_rect.min.y),
                Vec2::new(x + 1.0, graph_rect.max.y),
            );
            renderer.draw_rect(line, Some(grid_color), None);
        }

        if self.samples.len() >= 2 {
            let mut points = Vec::with_capacity(self.samples.len());
            for sample in &self.samples {
                points.push(Vec2::new(
                    graph_rect.min.x + sample.x * graph_rect.width(),
                    graph_rect.max.y - sample.y * graph_rect.height(),
                ));
            }
            renderer.draw_polyline(
                &points,
                StrokeStyle::new(tone(self.accent, 0.9, 1.1), 3.0),
                false,
            );
        }

        let marker_pos = Vec2::new(
            graph_rect.min.x + self.progress * graph_rect.width(),
            graph_rect.max.y - self.value * graph_rect.height(),
        );
        let marker_color = tone(self.accent, 0.8, 1.0);
        renderer.draw_circle(
            marker_pos,
            8.0,
            Some(marker_color),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(16, 20, 32, 200),
                2.0,
            )),
        );

        let guide_color = tone(self.accent, 0.6, 0.6);
        let vertical = Rect::from_min_max(
            Vec2::new(marker_pos.x - 1.0, graph_rect.min.y),
            Vec2::new(marker_pos.x + 1.0, graph_rect.max.y),
        );
        let horizontal = Rect::from_min_max(
            Vec2::new(graph_rect.min.x, marker_pos.y - 1.0),
            Vec2::new(graph_rect.max.x, marker_pos.y + 1.0),
        );
        renderer.draw_rect(vertical, Some(guide_color.with_alpha(90)), None);
        renderer.draw_rect(horizontal, Some(guide_color.with_alpha(90)), None);

        let label = format!(
            "t = {:>5.2}% · value = {:>5.3}",
            self.progress * 100.0,
            self.value
        );
        renderer.draw_text(
            Vec2::new(graph_rect.min.x, graph_rect.min.y - 24.0),
            &label,
            Color32::from_rgb(210, 220, 250),
            16.0,
            None,
        );

        let arrow_y = self.bounds.max.y - 24.0;
        let arrow_color = tone(self.accent, 0.7, 0.9);
        let arrow = if matches!(self.direction, PlayDirection::Forward) {
            vec![
                Vec2::new(graph_rect.min.x, arrow_y),
                Vec2::new(graph_rect.max.x - 18.0, arrow_y),
                Vec2::new(graph_rect.max.x - 26.0, arrow_y - 6.0),
                Vec2::new(graph_rect.max.x - 26.0, arrow_y + 6.0),
            ]
        } else {
            vec![
                Vec2::new(graph_rect.max.x, arrow_y),
                Vec2::new(graph_rect.min.x + 18.0, arrow_y),
                Vec2::new(graph_rect.min.x + 26.0, arrow_y - 6.0),
                Vec2::new(graph_rect.min.x + 26.0, arrow_y + 6.0),
            ]
        };
        renderer.draw_polyline(&arrow, StrokeStyle::new(arrow_color, 3.0), false);
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct AnimationApp {
    window: Arc<Window>,
    context: RenderContext<'static>,
    surface_config: SurfaceConfiguration,
    ui_renderer: UiRenderer,
    pending_mesh: UiMesh,
    ui: AnimationUi,
    input: InputManager,
    last_input: InputFrame,
    current_cursor_icon: Option<CursorIcon>,
    animator: Animator,
    shared: Arc<Mutex<AnimatedShared>>,
    database: AnimationDatabase,
    easing_index: usize,
    loop_mode: LoopMode,
    play_state: PlayState,
    current_direction: PlayDirection,
    linear_progress: f32,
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

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("animation.ui.device"),
                    ..Default::default()
                },
                None,
            )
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
        let present_mode = surface_caps
            .present_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::PresentMode::Fifo)
            .unwrap_or(surface_caps.present_modes[0]);
        let config = SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let mut context = RenderContext::new(
            instance.clone(),
            device.clone(),
            queue.clone(),
            Some(surface),
            Some(config.clone()),
        );

        let mut database = AnimationDatabase::with_builtin_curves();
        for preset in CARD_PRESETS {
            let key = preset.key.to_string();
            database.register_curve_if_absent(key.clone(), || easing_for_key(&key).curve());
        }

        let mut ui = AnimationUi::new(0);
        let font_atlas = ui.font_atlas();

        let mut ui_renderer = UiRenderer::new(
            device.as_ref(),
            queue.as_ref(),
            config.format,
            config.width,
            config.height,
            font_atlas,
        );
        ui_renderer.set_clear_color(wgpu::Color {
            r: 0.06,
            g: 0.07,
            b: 0.1,
            a: 1.0,
        });

        let mut app = Self {
            window,
            context,
            surface_config: config,
            ui_renderer,
            pending_mesh: UiMesh::default(),
            ui,
            input: InputManager::new(),
            last_input: InputFrame::default(),
            current_cursor_icon: None,
            animator: Animator::new(),
            shared: Arc::new(Mutex::new(AnimatedShared::default())),
            database,
            easing_index: 0,
            loop_mode: LoopMode::Once,
            play_state: PlayState::Idle,
            current_direction: PlayDirection::Forward,
            linear_progress: 0.0,
            last_frame: Instant::now(),
        };

        app.update_curve_preview();
        app.reset_animation_state();
        app
    }

    fn font_atlas(&self) -> SharedFontAtlas {
        self.ui.font_atlas()
    }

    fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        self.input.handle_window_event(event);
        false
    }

    fn current_size(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(self.surface_config.width, self.surface_config.height)
    }

    fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }
        self.surface_config.width = new_size.width;
        self.surface_config.height = new_size.height;
        self.context.configure_surface(self.surface_config.clone());
        self.ui_renderer.resize(
            self.context.queue(),
            self.surface_config.width,
            self.surface_config.height,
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
        let size = Vec2::new(
            self.surface_config.width as f32,
            self.surface_config.height as f32,
        );
        let frame = self.ui.run_frame(size);
        let actions = self.ui.process_events(&frame);
        self.handle_ui_actions(actions);

        self.update_animation(dt);
        self.sync_animation_to_ui();

        let mesh = self.ui.render(size);
        self.pending_mesh = mesh;
        self.apply_cursor_icon(frame.cursor_icon);
    }

    fn handle_ui_actions(&mut self, actions: UiActions) {
        if let Some(index) = actions.selected_preset {
            if index < CARD_PRESETS.len() {
                self.easing_index = index;
                self.ui.set_active_preset(index);
                self.update_curve_preview();
                self.reset_animation_state();
            }
        }
        if let Some(mode) = actions.loop_mode {
            self.loop_mode = mode;
            self.ui.set_loop_mode(mode);
        }
        if actions.start_animation {
            self.start_animation();
        }
    }

    fn start_animation(&mut self) {
        self.begin_direction(PlayDirection::Forward, Some(0.0));
        self.ui.set_play_button_label("重新播放");
    }

    fn begin_direction(&mut self, direction: PlayDirection, reset_value: Option<f32>) {
        self.animator = Animator::new();
        if let Some(value) = reset_value {
            if let Ok(mut shared) = self.shared.lock() {
                shared.progress = value;
            }
            self.linear_progress = value;
        } else if matches!(direction, PlayDirection::Backward) {
            self.linear_progress = 1.0;
        }
        self.spawn_animation(direction);
        self.current_direction = direction;
        self.play_state = PlayState::Playing;
    }

    fn spawn_animation(&mut self, direction: PlayDirection) {
        let preset = &CARD_PRESETS[self.easing_index];
        let curve = self
            .database
            .curve(preset.key)
            .unwrap_or_else(|| easing_for_key(preset.key).curve());
        let getter_state = Arc::clone(&self.shared);
        let setter_state = Arc::clone(&self.shared);
        let target = AnimTarget::new(
            move || getter_state.lock().map(|s| s.progress).unwrap_or(0.0),
            move |value: f32| {
                if let Ok(mut state) = setter_state.lock() {
                    state.progress = value.clamp(0.0, 1.0);
                }
            },
        );
        let (start, end) = match direction {
            PlayDirection::Forward => (0.0, 1.0),
            PlayDirection::Backward => (1.0, 0.0),
        };
        let mut animation = Animation::new(start, end, ANIMATION_DURATION, curve, target);
        animation.on_start = Some(AnimationEvent {
            name: "animation_start".into(),
            payload: None,
        });
        animation.on_end = Some(AnimationEvent {
            name: "animation_end".into(),
            payload: None,
        });
        self.animator.add_anim(animation);
    }

    fn update_animation(&mut self, dt: f32) {
        self.animator.update(dt);
        if matches!(self.play_state, PlayState::Playing) {
            let delta = dt / ANIMATION_DURATION;
            match self.current_direction {
                PlayDirection::Forward => {
                    self.linear_progress = (self.linear_progress + delta).min(1.0);
                }
                PlayDirection::Backward => {
                    self.linear_progress = (self.linear_progress - delta).max(0.0);
                }
            }
        }
        if !self.animator.events.is_empty() {
            for event in self.animator.events.drain(..) {
                match event.name.as_str() {
                    "animation_start" => self.play_state = PlayState::Playing,
                    "animation_end" => match self.loop_mode {
                        LoopMode::Once => {
                            self.play_state = PlayState::Finished;
                            self.linear_progress = match self.current_direction {
                                PlayDirection::Forward => 1.0,
                                PlayDirection::Backward => 0.0,
                            };
                        }
                        LoopMode::Loop => {
                            self.begin_direction(PlayDirection::Forward, Some(0.0));
                        }
                        LoopMode::PingPong => {
                            if matches!(self.current_direction, PlayDirection::Forward) {
                                self.begin_direction(PlayDirection::Backward, None);
                                if let Ok(mut shared) = self.shared.lock() {
                                    shared.progress = 1.0;
                                }
                            } else {
                                self.begin_direction(PlayDirection::Forward, Some(0.0));
                            }
                        }
                    },
                    _ => {}
                }
            }
        }
    }

    fn sync_animation_to_ui(&mut self) {
        let eased = self
            .shared
            .lock()
            .map(|s| s.progress)
            .unwrap_or_default()
            .clamp(0.0, 1.0);
        self.ui.set_progress(self.linear_progress, eased);
        self.ui
            .set_preview_motion(self.linear_progress, eased, self.current_direction);

        let preset = &CARD_PRESETS[self.easing_index];
        match self.play_state {
            PlayState::Idle => {
                self.ui.set_status("点击“播放动画”启动缓动演示");
                self.ui.set_status_background(None);
            }
            PlayState::Playing => {
                let mut message = format!("播放中 · {}", preset.title);
                match self.loop_mode {
                    LoopMode::Loop => message.push_str(" · 循环"),
                    LoopMode::PingPong => message.push_str(" · 往复"),
                    LoopMode::Once => {}
                }
                message.push_str(&format!(
                    " · {:>3}%",
                    (self.linear_progress * 100.0).round()
                ));
                self.ui.set_status(&message);
                let bg = tone(self.ui.active_accent(), 0.5, 0.4).with_alpha(150);
                self.ui.set_status_background(Some(bg));
            }
            PlayState::Finished => {
                self.ui.set_status("播放完成，点击“重新播放”可再次体验");
                let bg = tone(self.ui.active_accent(), 0.3, 0.3).with_alpha(120);
                self.ui.set_status_background(Some(bg));
            }
        }
    }

    fn reset_animation_state(&mut self) {
        self.animator = Animator::new();
        self.play_state = PlayState::Idle;
        self.current_direction = PlayDirection::Forward;
        self.linear_progress = 0.0;
        if let Ok(mut shared) = self.shared.lock() {
            shared.progress = 0.0;
        }
        self.ui.set_progress(0.0, 0.0);
        self.ui.set_preview_motion(0.0, 0.0, PlayDirection::Forward);
        self.ui.set_status("点击“播放动画”启动缓动演示");
        self.ui.set_status_background(None);
        self.ui.set_play_button_label("播放动画");
    }

    fn update_curve_preview(&mut self) {
        let preset = &CARD_PRESETS[self.easing_index];
        let curve = self
            .database
            .curve(preset.key)
            .unwrap_or_else(|| easing_for_key(preset.key).curve());
        let mut samples = Vec::with_capacity(64);
        for i in 0..=60 {
            let t = i as f32 / 60.0;
            let value = curve.sample(t);
            samples.push(Vec2::new(t, value));
        }
        self.ui.set_curve_caption(preset.title, preset.subtitle);
        self.ui.set_preview_curve(samples);
        self.ui.set_preview_accent(preset.accent);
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

    fn render(&mut self) -> Result<(), SurfaceError> {
        let mesh = std::mem::take(&mut self.pending_mesh);
        self.ui_renderer.render(&self.context, mesh)
    }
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

fn build_sections_panel(initial_index: usize) -> SectionsBuild {
    let mut style = PanelStyle::default();
    style.background = Some(Color32::from_rgb(24, 28, 40));
    style.corner_radii = CornerRadii::same(26.0);
    style.border_color = Some(Color32::from_rgba_unmultiplied(58, 66, 92, 200));
    style.border_width = 1.0;
    style.shadow = Some(Shadow {
        offset: Vec2::new(0.0, 12.0),
        spread: 0.0,
        blur: 28.0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
    });
    let mut panel = Panel::with_style(style);
    panel.set_padding(24.0);
    panel.set_spacing(18.0);

    let mut header = Label::new("时间曲线收藏库");
    {
        let style = header.style_mut();
        style.font_size = 22.0;
        style.text_color = Color32::from_rgb(214, 224, 255);
        style.padding = Vec2::new(0.0, 0.0);
    }
    panel.push(header);

    let mut desc = Label::new("挑选不同的节奏，观察动画的表情");
    {
        let style = desc.style_mut();
        style.font_size = 16.0;
        style.text_color = Color32::from_rgb(148, 160, 192);
        style.padding = Vec2::new(0.0, 0.0);
    }
    panel.push(desc);

    let mut sections = Vec::new();
    for definition in CARD_SECTIONS {
        let mut section_style = PanelStyle::default();
        section_style.background = Some(Color32::from_rgb(20, 24, 36));
        section_style.corner_radii = CornerRadii::same(18.0);
        section_style.border_color = Some(Color32::from_rgba_unmultiplied(52, 60, 84, 180));
        section_style.border_width = 1.0;
        let mut section_panel = Panel::with_style(section_style);
        section_panel.set_padding(18.0);
        section_panel.set_spacing(12.0);

        let mut title = Label::new(format!("{} · {}", definition.title, definition.subtitle));
        {
            let style = title.style_mut();
            style.font_size = 18.0;
            style.text_color = Color32::from_rgb(206, 216, 246);
            style.padding = Vec2::new(0.0, 0.0);
        }
        section_panel.push(title);

        let mut wrap = WrapBox::new();
        wrap.set_spacing(Vec2::new(16.0, 16.0));
        wrap.set_padding(Vec2::new(4.0, 4.0));
        let wrap_id = wrap.id();
        let mut cards = Vec::new();
        for &index in definition.items {
            if let Some(preset) = CARD_PRESETS.get(index) {
                let mut button = Button::new(format!("{}\n{}", preset.title, preset.subtitle));
                *button.style_mut() = card_button_style(preset.accent, index == initial_index);
                let button_id = wrap.push(button);
                cards.push(CardEntry {
                    button_id,
                    preset_index: index,
                    accent: preset.accent,
                });
            }
        }
        section_panel.add_child(Box::new(wrap));
        let container_panel = panel.add_child(Box::new(section_panel));
        sections.push(CardSection {
            container_panel,
            wrap_id,
            cards,
        });
    }

    SectionsBuild { panel, sections }
}

fn build_preview_panel(accent: Color32) -> PreviewBuild {
    let mut style = PanelStyle::default();
    style.background = Some(Color32::from_rgb(28, 32, 50));
    style.corner_radii = CornerRadii::same(28.0);
    style.border_color = Some(Color32::from_rgba_unmultiplied(68, 78, 112, 210));
    style.border_width = 1.0;
    style.shadow = Some(Shadow {
        offset: Vec2::new(0.0, 20.0),
        spread: 0.0,
        blur: 40.0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 160),
    });
    let mut panel = Panel::with_style(style);
    panel.set_padding(28.0);
    panel.set_spacing(18.0);

    let mut header = Label::new("动画播放实验台");
    {
        let style = header.style_mut();
        style.font_size = 22.0;
        style.text_color = Color32::from_rgb(220, 230, 255);
        style.padding = Vec2::new(0.0, 0.0);
    }
    panel.push(header);

    let mut curve_label = Label::new("缓动曲线");
    {
        let style = curve_label.style_mut();
        style.font_size = 17.0;
        style.text_color = Color32::from_rgb(168, 186, 224);
        style.padding = Vec2::new(0.0, 0.0);
    }
    let curve_label_id = panel.push(curve_label);

    let mut canvas = PreviewCanvas::new();
    canvas.set_accent(accent);
    let preview_canvas = panel.add_child(Box::new(canvas));

    let mut bar_style = ProgressBarStyle {
        background: Color32::from_rgb(22, 26, 38),
        fill_color: tone(accent, 0.9, 1.0),
        border_color: Some(Color32::from_rgba_unmultiplied(62, 74, 104, 180)),
        border_width: 1.0,
        text_color: Color32::white(),
        font_size: 16.0,
        preferred_size: Vec2::new(420.0, 26.0),
        show_value: false,
    };
    let progress_bar = panel.push(ProgressBar::with_style(0.0, 1.0, bar_style));

    let mut info_row = HBox::new();
    info_row.set_spacing(16.0);
    let mut progress_label = Label::new("时间进度 · 0%");
    {
        let style = progress_label.style_mut();
        style.font_size = 15.0;
        style.text_color = Color32::from_rgb(188, 200, 234);
        style.padding = Vec2::new(0.0, 0.0);
    }
    let progress_label_id = info_row.push(progress_label);

    let mut value_label = Label::new("曲线输出 · 0.000");
    {
        let style = value_label.style_mut();
        style.font_size = 15.0;
        style.text_color = Color32::from_rgb(188, 200, 234);
        style.padding = Vec2::new(0.0, 0.0);
    }
    let value_label_id = info_row.push(value_label);
    panel.add_child(Box::new(info_row));

    let mut controls_row = HBox::new();
    controls_row.set_spacing(16.0);

    let mut play_button = Button::new("播放动画");
    *play_button.style_mut() = play_button_style(accent);
    let play_button_id = controls_row.push(play_button);

    let mut loop_wrap = WrapBox::new();
    loop_wrap.set_spacing(Vec2::new(12.0, 12.0));
    loop_wrap.set_padding(Vec2::new(4.0, 4.0));
    let mut loop_buttons = Vec::new();
    for option in LOOP_OPTIONS {
        let mut button = Button::new(option.label);
        *button.style_mut() = loop_button_style(option.mode, option.mode == LoopMode::Once);
        let id = loop_wrap.push(button);
        loop_buttons.push((id, option.mode));
    }
    let loop_wrap_id = loop_wrap.id();
    controls_row.add_child(Box::new(loop_wrap));
    let controls_row_id = panel.add_child(Box::new(controls_row));

    let mut status_label = Label::new("点击“播放动画”启动缓动演示");
    {
        let style = status_label.style_mut();
        style.font_size = 16.0;
        style.text_color = Color32::from_rgb(206, 216, 244);
        style.background = Some(Color32::from_rgb(24, 28, 40));
        style.border_color = Some(Color32::from_rgba_unmultiplied(54, 62, 90, 160));
        style.border_width = 1.0;
        style.padding = Vec2::new(14.0, 10.0);
    }
    let status_label_id = panel.push(status_label);

    PreviewBuild {
        panel,
        curve_label: curve_label_id,
        preview_canvas,
        progress_bar,
        progress_label: progress_label_id,
        value_label: value_label_id,
        status_label: status_label_id,
        play_button: play_button_id,
        controls_row: controls_row_id,
        loop_wrap: loop_wrap_id,
        loop_buttons,
    }
}

fn card_button_style(accent: Color32, active: bool) -> ButtonStyle {
    let base = Color32::from_rgb(26, 30, 46);
    let highlight = tone(accent, 0.85, 1.05);
    let normal_bg = if active { highlight } else { base };
    let hover_bg = if active {
        tone(highlight, 0.9, 1.1)
    } else {
        tone(base, 1.0, 1.08)
    };
    let text_color = if active {
        Color32::from_rgb(244, 246, 255)
    } else {
        Color32::from_rgb(208, 218, 248)
    };
    let border = if active {
        Some(tone(accent, 0.7, 1.0))
    } else {
        Some(Color32::from_rgba_unmultiplied(58, 66, 96, 180))
    };
    ButtonStyle {
        normal: ButtonVisual::new(normal_bg, text_color, border),
        hover: ButtonVisual::new(hover_bg, text_color, border),
        focus: ButtonVisual::new(tone(normal_bg, 0.9, 0.95), text_color, border),
        pressed: ButtonVisual::new(tone(normal_bg, 0.85, 0.85), text_color, border),
        disabled: ButtonVisual::new(Color32::from_rgb(36, 40, 50), text_color, border),
        border_width: 1.0,
        padding: Vec2::new(16.0, 16.0),
        font_size: 18.0,
        min_size: Vec2::new(168.0, 120.0),
        corner_radii: CornerRadii::same(18.0),
        shadow: Some(Shadow {
            offset: Vec2::new(0.0, 8.0),
            spread: 0.0,
            blur: 20.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if active { 180 } else { 120 }),
        }),
    }
}

fn loop_button_style(mode: LoopMode, active: bool) -> ButtonStyle {
    let accent = match mode {
        LoopMode::Once => Color32::from_rgb(90, 104, 150),
        LoopMode::Loop => Color32::from_rgb(94, 168, 255),
        LoopMode::PingPong => Color32::from_rgb(240, 168, 120),
    };
    let normal_bg = if active {
        tone(accent, 0.9, 1.0)
    } else {
        Color32::from_rgb(28, 32, 46)
    };
    let text_color = if active {
        Color32::from_rgb(236, 240, 255)
    } else {
        Color32::from_rgb(186, 198, 232)
    };
    ButtonStyle {
        normal: ButtonVisual::new(normal_bg, text_color, Some(tone(accent, 0.6, 0.9))),
        hover: ButtonVisual::new(
            tone(normal_bg, 0.95, 1.05),
            text_color,
            Some(tone(accent, 0.6, 1.0)),
        ),
        focus: ButtonVisual::new(
            tone(normal_bg, 0.9, 0.95),
            text_color,
            Some(tone(accent, 0.6, 0.9)),
        ),
        pressed: ButtonVisual::new(
            tone(normal_bg, 0.85, 0.85),
            text_color,
            Some(tone(accent, 0.6, 0.8)),
        ),
        disabled: ButtonVisual::new(Color32::from_rgb(30, 34, 46), text_color, None),
        border_width: 1.0,
        padding: Vec2::new(12.0, 8.0),
        font_size: 15.0,
        min_size: Vec2::new(80.0, 36.0),
        corner_radii: CornerRadii::same(12.0),
        shadow: Some(Shadow {
            offset: Vec2::new(0.0, 4.0),
            spread: 0.0,
            blur: 12.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if active { 160 } else { 100 }),
        }),
    }
}

fn play_button_style(accent: Color32) -> ButtonStyle {
    ButtonStyle {
        normal: ButtonVisual::new(accent, Color32::white(), Some(tone(accent, 0.6, 0.9))),
        hover: ButtonVisual::new(
            tone(accent, 0.9, 1.1),
            Color32::white(),
            Some(tone(accent, 0.6, 1.0)),
        ),
        focus: ButtonVisual::new(
            tone(accent, 0.8, 0.95),
            Color32::white(),
            Some(tone(accent, 0.6, 0.9)),
        ),
        pressed: ButtonVisual::new(
            tone(accent, 0.75, 0.85),
            Color32::white(),
            Some(tone(accent, 0.6, 0.8)),
        ),
        disabled: ButtonVisual::new(
            Color32::from_rgb(50, 58, 74),
            Color32::from_rgb(180, 190, 210),
            None,
        ),
        border_width: 1.0,
        padding: Vec2::new(20.0, 12.0),
        font_size: 18.0,
        min_size: Vec2::new(148.0, 44.0),
        corner_radii: CornerRadii::same(14.0),
        shadow: Some(Shadow {
            offset: Vec2::new(0.0, 6.0),
            spread: 0.0,
            blur: 16.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, 150),
        }),
    }
}

fn main() {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window_attributes = WindowAttributes::default()
        .with_title("UI Animation Showcase")
        .with_inner_size(PhysicalSize::new(1080, 720));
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
                                        other => error!("render error: {other:?}"),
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
