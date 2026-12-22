//! Interactive tuning of the real Blueprint Pin renderer on an in-memory sample.
#![cfg(not(target_arch = "wasm32"))]

#[path = "pin_effects/preset.rs"]
mod preset;

use anyhow::Result;
use blueprint_editor::{BlueprintEditor, NodeId, NodeTemplate, PinDirection, PinType};
use blueprint_editor_frontend::{
    blueprint_surface::BlueprintViews,
    pin_effects::{PinEffectParameter, PinEffectsPreview},
};
use eui::{
    Align, Button, HBox, Label, LinearSlot, Message, MessageConfig, MessageKind, SizeBox, Theme,
    UiAction, UiActionKind, UiActionValue, UiFrame, UiRuntime, UiScene, VBox, WidgetId,
    widgets::{Checkbox, ScrollView, Slider},
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::Vec2;
use preset::{DISTANCE_MAX, DISTANCE_MIN, DISTANCE_STEP, Preset, PreviewMode};
use std::{collections::BTreeMap, sync::Arc};

impl PreviewMode {
    fn hint(self) -> &'static str {
        match self {
            Self::Fusion => "兼容 Pin · 按住 Cmd 在画布上左拖端点，松开 Cmd 或左键后固定",
            Self::Conversion => "整数转字符串 · 按住 Cmd 在画布上左拖端点，松开 Cmd 或左键后固定",
            Self::Repulsion => "不兼容 Pin · 按住 Cmd 在画布上左拖端点，松开 Cmd 或左键后固定",
            Self::Dissolve => "删除消散 · 循环预览 Print String，拖动滑块实时调节，再次点击重播",
            Self::Manual => "可从 Pin 手动拖线，或按住 Cmd 在画布上左拖并固定端点。Esc 取消",
        }
    }
}

struct Sample {
    source: NodeId,
    numeric: NodeId,
    target: NodeId,
    string: usize,
    boolean: usize,
}

struct SliderRow {
    slider: WidgetId,
    caption: WidgetId,
}

struct PinEffectsLab {
    runtime: UiRuntime,
    canvas: BlueprintViews,
    sample: Sample,
    current: Preset,
    rows: Vec<(PinEffectParameter, SliderRow)>,
    actions: BTreeMap<WidgetId, PreviewMode>,
    reset: WidgetId,
    save_preset: WidgetId,
    load_preset: WidgetId,
    message: WidgetId,
    distance_row: SliderRow,
    mode_label: WidgetId,
    brush_guide: WidgetId,
    controls_scroll: WidgetId,
    dissolve_active: bool,
    focus_parameters_on_first_frame: bool,
}

fn grow() -> LinearSlot {
    LinearSlot {
        grow: 1.,
        cross_align: Align::Stretch,
        ..Default::default()
    }
}

fn stretch() -> LinearSlot {
    LinearSlot {
        cross_align: Align::Stretch,
        ..Default::default()
    }
}

fn set_label(scene: &mut UiScene, id: WidgetId, text: impl Into<String>) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Label>()
            .expect("label")
            .set_text(text);
    });
}

impl SliderRow {
    fn add(box_: &mut VBox, label: &str, min: f32, max: f32, step: f32, value: f32) -> Self {
        let caption = box_.push(Label::new(format!("{label}   {value:.2}")));
        let mut slider = Slider::new(min, max);
        slider.set_step(Some(step));
        slider.set_value(value);
        let slider = box_
            .add_child_with_slot(Box::new(slider), stretch())
            .expect("slider slot");
        Self { slider, caption }
    }

    fn set_value(&self, scene: &mut UiScene, label: &str, value: f32) -> f32 {
        let value = scene
            .with_widget_mut_preserving_structure(self.slider, |widget| {
                let slider = widget
                    .as_any_mut()
                    .downcast_mut::<Slider>()
                    .expect("slider");
                slider.cancel_edit();
                slider.set_value(value);
                slider.value()
            })
            .expect("slider row");
        set_label(scene, self.caption, format!("{label}   {value:.2}"));
        value
    }
}

impl PinEffectsLab {
    fn sample() -> (BlueprintEditor, Sample) {
        let mut graph = BlueprintEditor::new();
        graph.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let source = graph.add_node(NodeTemplate::String, Vec2::new(0., 100.));
        let numeric = graph.add_node(NodeTemplate::Integer, Vec2::new(0., 280.));
        let target = graph.add_node(NodeTemplate::PrintString, Vec2::new(370., 30.));
        let pins = graph.node(target).expect("Print String").pins();
        let input = |kind| {
            pins.iter()
                .position(|pin| pin.direction == PinDirection::Input && pin.data_type == kind)
                .expect("preview input")
        };
        (
            graph,
            Sample {
                source,
                numeric,
                target,
                string: input(PinType::String),
                boolean: input(PinType::Boolean),
            },
        )
    }

    fn update_preview(&mut self) {
        let mode = self.current.mode;
        let show_guide = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(self.brush_guide, |widget| {
                let checkbox = widget
                    .as_any_mut()
                    .downcast_mut::<Checkbox>()
                    .expect("brush guide");
                checkbox.is_enabled() && checkbox.is_checked()
            })
            .unwrap_or(false);
        self.canvas.set_pin_effects_repulsion_guide(show_guide);
        self.canvas.set_pin_effects_tuning(self.current.tuning);
        self.canvas
            .set_pin_effects_manual_preview(mode == PreviewMode::Manual);
        let dissolve = mode == PreviewMode::Dissolve;
        if self.dissolve_active != dissolve {
            self.canvas
                .set_dissolve_preview(dissolve.then_some(self.sample.target));
            self.dissolve_active = dissolve;
        }
        self.canvas
            .set_pin_effects_preview((!dissolve).then_some(PinEffectsPreview {
                source_node: if mode == PreviewMode::Conversion {
                    self.sample.numeric
                } else {
                    self.sample.source
                },
                source_pin: 0,
                target_node: self.sample.target,
                target_pin: if mode == PreviewMode::Repulsion {
                    self.sample.boolean
                } else {
                    self.sample.string
                },
                offset: Vec2::new(-self.current.distance, 0.),
            }));
        self.canvas
            .invalidate_changed_views(self.runtime.scene_mut());
    }

    fn reset(&mut self) {
        self.apply_preset(Preset {
            mode: self.current.mode,
            ..Preset::default()
        });
    }

    fn apply_preset(&mut self, mut preset: Preset) {
        self.canvas.reset_pin_effects_preview_position();
        let scene = self.runtime.scene_mut();
        for (parameter, row) in &self.rows {
            let value = row.set_value(scene, parameter.label(), preset.tuning.value(*parameter));
            preset.tuning.set(*parameter, value);
        }
        preset.distance = self
            .distance_row
            .set_value(scene, "预览距离", preset.distance);
        set_label(scene, self.mode_label, preset.mode.hint());
        self.current = preset;
    }

    fn feedback(&mut self, kind: MessageKind, text: impl Into<String>) {
        self.runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(self.message, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Message>()
                    .expect("message")
                    .open(MessageConfig::new(text, kind));
            });
    }

    fn save_preset(&mut self) {
        match preset::path().and_then(|path| preset::save(&path, self.current)) {
            Ok(()) => self.feedback(MessageKind::Success, "已保存预设"),
            Err(error) => self.feedback(MessageKind::Error, format!("保存预设失败：{error:#}")),
        }
    }

    fn load_preset(&mut self, explicit: bool) -> bool {
        match preset::path().and_then(|path| preset::load(&path)) {
            Ok(Some(preset)) => {
                self.apply_preset(preset);
                if explicit {
                    self.feedback(MessageKind::Success, "已加载预设");
                }
                true
            }
            Ok(None) => {
                if explicit {
                    self.feedback(MessageKind::Warning, "还没有保存的预设");
                }
                false
            }
            Err(error) => {
                self.feedback(MessageKind::Error, format!("加载预设失败：{error:#}"));
                false
            }
        }
    }

    fn show_parameters(&mut self, mode: PreviewMode) {
        let scene = self.runtime.scene_mut();
        let caption_y = |id| {
            scene
                .with_widget(id, |widget| widget.bounds().min.y)
                .unwrap_or_default()
        };
        let dissolve_y = self
            .rows
            .iter()
            .find(|(p, _)| *p == PinEffectParameter::DissolveDuration)
            .map(|(_, row)| caption_y(row.caption) - caption_y(self.rows[0].1.caption))
            .unwrap_or_default();
        scene.with_widget_mut_preserving_structure(self.controls_scroll, |widget| {
            let scroll = widget
                .as_any_mut()
                .downcast_mut::<ScrollView>()
                .expect("scroll");
            match mode {
                PreviewMode::Fusion | PreviewMode::Conversion => {
                    scroll.set_scroll_offset(Vec2::ZERO)
                }
                PreviewMode::Repulsion => {
                    scroll.set_scroll_offset(Vec2::new(0., scroll.vertical_scroll_range()));
                }
                PreviewMode::Dissolve => scroll.set_scroll_offset(Vec2::new(0., dissolve_y)),
                PreviewMode::Manual => {}
            }
        });
    }

    fn action(&mut self, action: &UiAction) -> bool {
        match action.kind {
            UiActionKind::ValueChanged if action.source == self.brush_guide => {}
            UiActionKind::Activated if action.source == self.save_preset => {
                self.save_preset();
                return true;
            }
            UiActionKind::Activated if action.source == self.load_preset => {
                if !self.load_preset(true) {
                    return true;
                }
                self.show_parameters(self.current.mode);
            }
            UiActionKind::Activated if action.source == self.reset => self.reset(),
            UiActionKind::Activated => {
                let Some(&mode) = self.actions.get(&action.source) else {
                    return false;
                };
                if mode == PreviewMode::Dissolve && self.dissolve_active {
                    self.canvas.set_dissolve_preview(Some(self.sample.target));
                }
                self.current.mode = mode;
                set_label(self.runtime.scene_mut(), self.mode_label, mode.hint());
                self.show_parameters(mode);
            }
            UiActionKind::ValueChanged | UiActionKind::EditCancelled => {
                let UiActionValue::Number(value) = action.value else {
                    return false;
                };
                if action.source == self.distance_row.slider {
                    self.current.distance = value as f32;
                    set_label(
                        self.runtime.scene_mut(),
                        self.distance_row.caption,
                        format!("预览距离   {:.2}", self.current.distance),
                    );
                } else {
                    let Some((parameter, row)) = self
                        .rows
                        .iter()
                        .find(|(_, row)| row.slider == action.source)
                    else {
                        return false;
                    };
                    let parameter = *parameter;
                    let caption = row.caption;
                    self.current.tuning.set(parameter, value as f32);
                    set_label(
                        self.runtime.scene_mut(),
                        caption,
                        format!(
                            "{}   {:.2}",
                            parameter.label(),
                            self.current.tuning.value(parameter)
                        ),
                    );
                }
            }
            _ => return false,
        }
        self.update_preview();
        true
    }
}

impl EuiApplication for PinEffectsLab {
    fn init() -> Self {
        let current = Preset::default();
        let mut root = VBox::new();
        root.set_padding(Vec2::splat(12.));
        root.set_spacing(10.);
        let mut bar = HBox::new();
        bar.set_spacing(8.);
        let actions = BTreeMap::from([
            (bar.push(Button::new("融合预览")), PreviewMode::Fusion),
            (bar.push(Button::new("排斥预览")), PreviewMode::Repulsion),
            (bar.push(Button::new("转换融合")), PreviewMode::Conversion),
            (bar.push(Button::new("手动拖线")), PreviewMode::Manual),
            (bar.push(Button::new("删除消散")), PreviewMode::Dissolve),
        ]);
        let reset = bar.push(Button::new("恢复默认"));
        let save_preset = bar.push(Button::new("保存预设"));
        let load_preset = bar.push(Button::new("加载预设"));
        root.push(bar);
        let mode_label = root.push(Label::new(current.mode.hint()));

        let mut panel_body = VBox::new();
        panel_body.set_spacing(6.);
        let brush_guide = panel_body.push(Checkbox::new("显示笔刷范围"));
        let distance_row = SliderRow::add(
            &mut panel_body,
            "预览距离",
            DISTANCE_MIN,
            DISTANCE_MAX,
            DISTANCE_STEP,
            current.distance,
        );
        let mut controls = VBox::new();
        controls.set_spacing(6.);
        let mut rows = Vec::new();
        let mut last_group = None;
        for &parameter in PinEffectParameter::ALL {
            let group = parameter.group();
            if last_group != Some(group) {
                controls.push(Label::new(group.label()));
                last_group = Some(group);
            }
            let (min, max) = parameter.range();
            let row = SliderRow::add(
                &mut controls,
                parameter.label(),
                min,
                max,
                parameter.step(),
                current.tuning.value(parameter),
            );
            rows.push((parameter, row));
        }

        let mut scroll = ScrollView::with_content(Box::new(controls));
        scroll.set_allow_horizontal_scroll(false);
        let controls_scroll = scroll.id();
        panel_body
            .add_child_with_slot(Box::new(scroll), grow())
            .expect("scroll slot");
        let mut panel = SizeBox::new().with_child(panel_body);
        panel.set_padding(Vec2::ZERO);
        panel.set_width(Some(330.));
        let (graph, sample) = Self::sample();
        let canvas = BlueprintViews::new();
        canvas.sync(Some(Arc::new(graph)), None, String::new());
        canvas.set_edit_context(None, true, false);
        let mut body = HBox::new();
        body.set_spacing(12.);
        body.add_child_with_slot(canvas.canvas_widget(), grow())
            .expect("canvas slot");
        body.add_child_with_slot(Box::new(panel), stretch())
            .expect("parameter panel slot");
        root.add_child_with_slot(Box::new(body), grow())
            .expect("content slot");
        let mut messages = Message::new();
        messages.set_max_count(1);
        let message = root.push(messages);
        let mut scene = UiScene::new(root);
        scene.set_theme(Theme::dark()).expect("dark theme");
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("Cell icon pack"))
            .expect("valid icon pack");
        scene.set_icon_resources(eui::IconResourceContext::shared(icons));
        let mut app = Self {
            runtime: UiRuntime::new(scene),
            canvas,
            sample,
            current,
            rows,
            actions,
            reset,
            save_preset,
            load_preset,
            message,
            distance_row,
            mode_label,
            brush_guide,
            controls_scroll,
            dissolve_active: false,
            focus_parameters_on_first_frame: false,
        };
        app.focus_parameters_on_first_frame = app.load_preset(false);
        app.update_preview();
        app
    }

    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = std::mem::take(&mut self.focus_parameters_on_first_frame);
        if changed {
            self.show_parameters(self.current.mode);
        }
        for action in &frame.actions {
            changed |= self.action(action);
        }
        if changed {
            let (base, overlay) = self.runtime.render_split(size);
            FrameOutput::with_overlay(base, overlay, true)
        } else {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
    }
}

fn main() -> Result<()> {
    run_app::<PinEffectsLab>(
        WindowSpec::new("蓝图 Pin 特效调参", (1200, 780))
            .with_app_name("Cell Pin Effects Lab")
            .with_min_size(900, 550),
    )
}
