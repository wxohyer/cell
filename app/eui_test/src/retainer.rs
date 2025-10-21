use std::path::PathBuf;

use crate::runtime::{DemoCommand, DemoUi};
use eui::{
    Button, ButtonEvent, Frame, FrameContainer, Label, Panel, RetainerPanel, RetainerUpdateMode,
    SegmentedControl, SegmentedEvent, Style, Text, TextStyle, UiFrame, UiRuntime, Widget, WidgetId,
};
use input::UiInputFrame;
use log::info;
use math::{Color32, CornerRadii, UiMesh, Vec2};
use wgpu::Color;

const RETAINER_CAPTURE_DIR: &str = "captures/retainer_panel";
const UPDATE_MODE_OPTIONS: [&str; 3] = ["每帧刷新", "脏时刷新", "间隔 3 帧"];

pub struct RetainerPanelUi {
    runtime: UiRuntime,
    retainer_id: WidgetId,
    capture_button_id: WidgetId,
    capture_status_label_id: WidgetId,
    invalidate_button_id: WidgetId,
    mode_segmented_id: WidgetId,
    mode_status_label_id: WidgetId,
    pending_commands: Vec<DemoCommand>,
    capture_sequence: u32,
    current_mode: RetainerUpdateMode,
}

impl RetainerPanelUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let mut root = Panel::new();
        root.set_padding(32.0);
        root.set_spacing(20.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 30.0;
        title_style.color = Color32::from_rgb(235, 235, 245);
        root.push(Text::new("RetainerPanel 缓存演示", title_style));

        let mut intro_style = TextStyle::default();
        intro_style.font_size = 16.0;
        intro_style.color = Color32::from_rgb(195, 200, 210);
        root.push(Text::new(
            "RetainerPanel 会缓存内部控件树的绘制结果。通过下方按钮可以触发缓存失效或导出当前缓存为 PNG 图片。",
            intro_style,
        ));

        let mut retainer_content = Panel::new();
        retainer_content.set_padding(18.0);
        retainer_content.set_spacing(12.0);
        retainer_content.push(Label::new("RetainerPanel 内部示例内容"));
        retainer_content.push(Label::new("• 这里展示了一段静态文本和一个装饰性的框架"));
        retainer_content.push(Label::new("• 可使用右侧按钮手动失效缓存或导出截图"));

        let base_style = Style::default();
        let frame = Frame::window(&base_style).with_rounding(CornerRadii::same(8.0));
        let framed = FrameContainer::new(frame, Box::new(retainer_content));

        let mut retainer = RetainerPanel::new(Box::new(framed));
        retainer.set_update_mode(RetainerUpdateMode::WhenDirty);
        let retainer_id = root.add_child(Box::new(retainer));

        let mode_status_label_id = root.push(Label::new("当前刷新模式：脏时刷新"));

        let mode_segmented_id = root.push(SegmentedControl::new(UPDATE_MODE_OPTIONS));

        let capture_status_label_id = root.push(Label::new("缓存导出：尚未执行"));

        let invalidate_button_id = root.push(Button::new("手动失效缓存"));
        let capture_button_id = root.push(Button::new("导出当前缓存为 PNG"));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            retainer_id,
            capture_button_id,
            capture_status_label_id,
            invalidate_button_id,
            mode_segmented_id,
            mode_status_label_id,
            pending_commands: Vec::new(),
            capture_sequence: 1,
            current_mode: RetainerUpdateMode::WhenDirty,
        }
    }

    pub fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    pub fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    pub fn update(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    pub fn render(&mut self, size: Vec2) -> UiMesh {
        self.runtime.render(size)
    }

    fn handle_capture_request(&mut self) -> bool {
        let Some(retainer) = self.widget::<RetainerPanel>(self.retainer_id) else {
            return self.set_label_text(
                self.capture_status_label_id,
                "缓存导出：未找到 RetainerPanel 控件",
            );
        };

        let Some(mesh) = retainer.cached_mesh() else {
            return self.set_label_text(
                self.capture_status_label_id,
                "缓存导出：当前缓存为空，先触发一次绘制",
            );
        };

        let bounds = retainer.bounds();
        let mut width = bounds.width().ceil() as u32;
        let mut height = bounds.height().ceil() as u32;
        if width == 0 || height == 0 {
            width = 512;
            height = 512;
        }

        let file_name = format!("retainer_capture_{:03}.png", self.capture_sequence);
        self.capture_sequence = self.capture_sequence.wrapping_add(1);
        let path = PathBuf::from(RETAINER_CAPTURE_DIR).join(file_name);

        self.pending_commands
            .push(DemoCommand::SaveRetainerCapture {
                mesh,
                size: (width, height),
                path: path.clone(),
                clear_color: Color {
                    r: 0.07,
                    g: 0.07,
                    b: 0.08,
                    a: 0.0,
                },
            });

        info!("Requested retainer capture -> {}", path.display());
        self.set_label_text(
            self.capture_status_label_id,
            format!("缓存导出：已请求保存到 {}", path.display()),
        )
    }

    fn handle_invalidate_request(&mut self) -> bool {
        let Some(retainer) = self.widget_mut::<RetainerPanel>(self.retainer_id) else {
            return false;
        };
        retainer.invalidate();
        self.set_label_text(self.capture_status_label_id, "缓存导出：等待新的缓存内容")
    }

    fn apply_mode_selection(&mut self, index: usize) -> bool {
        let mode = match index {
            0 => RetainerUpdateMode::Always,
            1 => RetainerUpdateMode::WhenDirty,
            2 => RetainerUpdateMode::Interval(3),
            _ => return false,
        };

        if mode == self.current_mode {
            return false;
        }

        self.current_mode = mode;
        if let Some(retainer) = self.widget_mut::<RetainerPanel>(self.retainer_id) {
            retainer.set_update_mode(mode);
            retainer.invalidate();
        }

        let label = match mode {
            RetainerUpdateMode::Always => "当前刷新模式：每帧刷新".to_string(),
            RetainerUpdateMode::WhenDirty => "当前刷新模式：脏时刷新".to_string(),
            RetainerUpdateMode::Interval(interval) => {
                format!("当前刷新模式：每 {interval} 帧刷新")
            }
        };
        self.set_label_text(self.mode_status_label_id, label)
    }

    fn set_label_text(&mut self, id: WidgetId, text: impl Into<String>) -> bool {
        let new_text = text.into();
        if let Some(label) = self.widget_mut::<Label>(id) {
            if label.text() != new_text {
                label.set_text(new_text);
                return true;
            }
        }
        false
    }

    fn widget<T: 'static>(&self, id: WidgetId) -> Option<&T> {
        let widget = self.runtime.scene().widget(id)?;
        widget.as_any().downcast_ref::<T>()
    }

    fn widget_mut<T: 'static>(&mut self, id: WidgetId) -> Option<&mut T> {
        let widget = self.runtime.scene_mut().widget_mut(id)?;
        widget.as_any_mut().downcast_mut::<T>()
    }
}

impl DemoUi for RetainerPanelUi {
    fn init() -> Self {
        Self::new()
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        Self::font_atlas(self)
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        Self::apply_input(self, input);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        Self::update(self, size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut ui_changed = false;

        for (id, event) in &frame.button_events {
            if *id == self.capture_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.handle_capture_request();
            } else if *id == self.invalidate_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.handle_invalidate_request();
            }
        }

        for (id, event) in &frame.segmented_events {
            if *id == self.mode_segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    ui_changed |= self.apply_mode_selection(*index);
                }
            }
        }

        if ui_changed {
            self.render(size)
        } else {
            frame.mesh
        }
    }

    fn drain_commands(&mut self) -> Vec<DemoCommand> {
        std::mem::take(&mut self.pending_commands)
    }
}
