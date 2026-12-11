//! Interactive tuning of the real Blueprint Pin renderer on an in-memory sample.
#![cfg(not(target_arch = "wasm32"))]

use anyhow::Result;
use blueprint_editor::{BlueprintEditor, NodeId, NodeTemplate, PinDirection, PinType};
use blueprint_editor_frontend::{
    blueprint_surface::BlueprintViews,
    pin_effects::{PinEffectGroup, PinEffectParameter, PinEffectsPreview, PinEffectsTuning},
};
use eui::{
    Align, Button, HBox, Label, LinearSlot, SizeBox, Theme, UiAction, UiActionKind, UiActionValue,
    UiFrame, UiRuntime, UiScene, VBox, WidgetId,
    widgets::{ScrollView, Slider},
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::Vec2;
use std::{collections::BTreeMap, sync::Arc};

const PREVIEW_DISTANCE: f32 = 16.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewMode {
    Fusion,
    Conversion,
    Repulsion,
    Manual,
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
    tuning: PinEffectsTuning,
    rows: Vec<(PinEffectParameter, SliderRow)>,
    actions: BTreeMap<WidgetId, PreviewMode>,
    reset: WidgetId,
    distance_slider: WidgetId,
    distance_label: WidgetId,
    mode_label: WidgetId,
    controls_scroll: WidgetId,
    repulsion_heading: WidgetId,
    distance: f32,
    mode: PreviewMode,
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
}

impl PinEffectsLab {
    fn sample() -> (BlueprintEditor, Sample) {
        let mut graph = BlueprintEditor::new();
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

    fn label(&mut self, id: WidgetId, text: String) {
        self.runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .expect("label")
                    .set_text(text);
            });
    }

    fn update_preview(&mut self) {
        self.canvas.set_pin_effects_tuning(self.tuning);
        self.canvas
            .set_pin_effects_manual_preview(self.mode == PreviewMode::Manual);
        self.canvas.set_pin_effects_preview(match self.mode {
            PreviewMode::Fusion | PreviewMode::Conversion | PreviewMode::Repulsion => {
                Some(PinEffectsPreview {
                    source_node: if self.mode == PreviewMode::Conversion {
                        self.sample.numeric
                    } else {
                        self.sample.source
                    },
                    source_pin: 0,
                    target_node: self.sample.target,
                    target_pin: if self.mode == PreviewMode::Repulsion {
                        self.sample.boolean
                    } else {
                        self.sample.string
                    },
                    offset: Vec2::new(-self.distance, 0.),
                })
            }
            PreviewMode::Manual => None,
        });
        self.canvas
            .invalidate_changed_views(self.runtime.scene_mut());
    }

    fn reset(&mut self) {
        self.tuning = PinEffectsTuning::default();
        self.distance = PREVIEW_DISTANCE;
        for (parameter, row) in &self.rows {
            let value = self.tuning.value(*parameter);
            let scene = self.runtime.scene_mut();
            scene.with_widget_mut_preserving_structure(row.slider, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Slider>()
                    .expect("slider")
                    .set_value(value);
            });
            scene.with_widget_mut_preserving_structure(row.caption, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .expect("label")
                    .set_text(format!("{}   {value:.2}", parameter.label()));
            });
        }
        self.runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(self.distance_slider, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Slider>()
                    .expect("slider")
                    .set_value(PREVIEW_DISTANCE);
            });
        self.label(
            self.distance_label,
            format!("预览距离   {PREVIEW_DISTANCE:.2}"),
        );
    }

    fn show_parameters(&mut self, mode: PreviewMode) {
        let scene = self.runtime.scene_mut();
        let heading_y = scene.with_widget(self.repulsion_heading, |widget| widget.bounds().min.y);
        scene.with_widget_mut_preserving_structure(self.controls_scroll, |widget| {
            let scroll = widget
                .as_any_mut()
                .downcast_mut::<ScrollView>()
                .expect("scroll");
            match (mode, heading_y) {
                (PreviewMode::Fusion | PreviewMode::Conversion, _) => {
                    scroll.set_scroll_offset(Vec2::ZERO)
                }
                (PreviewMode::Repulsion, Some(y)) => {
                    let offset = scroll.scroll_offset().y + y - scroll.viewport_rect().min.y;
                    scroll.set_scroll_offset(Vec2::new(0., offset));
                }
                _ => {}
            }
        });
    }

    fn action(&mut self, action: &UiAction) -> bool {
        match action.kind {
            UiActionKind::Activated if action.source == self.reset => self.reset(),
            UiActionKind::Activated => {
                let Some(&mode) = self.actions.get(&action.source) else {
                    return false;
                };
                self.mode = mode;
                let text = match mode {
                    PreviewMode::Fusion => "兼容 Pin · 拖动滑块观察融合",
                    PreviewMode::Conversion => "整数转字符串 · 可观察两种 Pin 颜色的混合",
                    PreviewMode::Repulsion => "不兼容 Pin · 拖动滑块观察排斥",
                    PreviewMode::Manual => "从粉色输出拖向粉色或红色输入。Esc 取消",
                };
                self.label(self.mode_label, text.into());
                self.show_parameters(mode);
            }
            UiActionKind::ValueChanged | UiActionKind::EditCancelled => {
                let UiActionValue::Number(value) = action.value else {
                    return false;
                };
                if action.source == self.distance_slider {
                    self.distance = value as f32;
                    self.label(
                        self.distance_label,
                        format!("预览距离   {:.2}", self.distance),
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
                    self.tuning.set(parameter, value as f32);
                    self.label(
                        caption,
                        format!(
                            "{}   {:.2}",
                            parameter.label(),
                            self.tuning.value(parameter)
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
        let tuning = PinEffectsTuning::default();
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
        ]);
        let reset = bar.push(Button::new("恢复默认"));
        root.push(bar);
        let mode_label = root.push(Label::new("兼容 Pin · 拖动滑块观察融合"));

        let mut panel_body = VBox::new();
        panel_body.set_spacing(6.);
        let distance = SliderRow::add(&mut panel_body, "预览距离", 0., 100., 0.5, PREVIEW_DISTANCE);
        let mut controls = VBox::new();
        controls.set_spacing(6.);
        let mut rows = Vec::new();
        let mut last_group = None;
        let mut repulsion_heading = None;
        for &parameter in PinEffectParameter::ALL.iter() {
            let group = parameter.group();
            if last_group != Some(group) {
                let heading = controls.push(Label::new(group.label()));
                if group == PinEffectGroup::Repulsion {
                    repulsion_heading = Some(heading);
                }
                last_group = Some(group);
            }
            let (min, max) = parameter.range();
            let row = SliderRow::add(
                &mut controls,
                parameter.label(),
                min,
                max,
                parameter.step(),
                tuning.value(parameter),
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
            tuning,
            rows,
            actions,
            reset,
            distance_slider: distance.slider,
            distance_label: distance.caption,
            mode_label,
            controls_scroll,
            repulsion_heading: repulsion_heading.expect("repulsion parameters"),
            distance: PREVIEW_DISTANCE,
            mode: PreviewMode::Fusion,
        };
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
        let mut changed = false;
        for action in &frame.actions {
            changed |= self.action(action);
        }
        if changed {
            FrameOutput::new(self.runtime.render(size), true)
        } else {
            FrameOutput::new(frame.mesh, frame.mesh_changed)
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
