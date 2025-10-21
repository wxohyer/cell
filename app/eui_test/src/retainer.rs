use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::runtime::{DemoAction, DemoUi};
use eui::{
    Button, ButtonEvent, Frame, FrameContainer, Label, LabelStyle, Panel, ProgressBar,
    RetainerPanel, Style, Text, TextStyle, UiFrame, UiRuntime, VBox, Widget, WidgetId,
};
use input::UiInputFrame;
use math::{Color32, CornerRadii, Rect, Stroke, UiMesh, Vec2};

const FRAME_COLORS: [Color32; 2] = [
    Color32::from_rgb(40, 76, 140),
    Color32::from_rgb(64, 120, 180),
];

struct RetainerCaptureRequest {
    mesh: UiMesh,
    bounds: Rect,
    path: PathBuf,
}

pub struct RetainerPanelUi {
    runtime: UiRuntime,
    retainer_id: WidgetId,
    capture_button_id: WidgetId,
    invalidate_button_id: WidgetId,
    status_label_id: WidgetId,
    retainer_status_label_id: WidgetId,
    retainer_progress_id: WidgetId,
    frame_color_index: usize,
    pending_captures: Vec<RetainerCaptureRequest>,
}

impl RetainerPanelUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));
        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(16.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 30.0;
        title_style.color = Color32::from_rgb(230, 240, 255);
        root.push(Text::new("RetainerPanel 缓存功能测试", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 17.0;
        info_style.color = Color32::from_rgb(196, 204, 220);
        root.push(Text::new(
            "RetainerPanel 会缓存子控件的绘制结果。点击按钮可以强制刷新或导出缓存。",
            info_style,
        ));

        let status_label_id = root.push(Label::new("状态：等待操作"));
        let capture_button_id = root.push(Button::new("保存缓存内容为 PNG"));
        let invalidate_button_id = root.push(Button::new("切换内容并强制刷新缓存"));

        let (retainer, retainer_status_label_id, retainer_progress_id) =
            Self::build_retainer_content();
        let retainer_id = retainer.id();
        root.add_child(Box::new(retainer));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            retainer_id,
            capture_button_id,
            invalidate_button_id,
            status_label_id,
            retainer_status_label_id,
            retainer_progress_id,
            frame_color_index: 0,
            pending_captures: Vec::new(),
        }
    }

    fn build_retainer_content() -> (RetainerPanel, WidgetId, WidgetId) {
        let mut retained = VBox::new();
        retained.set_padding(Vec2::splat(16.0));
        retained.set_spacing(12.0);

        let mut header_style = TextStyle::default();
        header_style.font_size = 22.0;
        header_style.color = Color32::from_rgb(240, 245, 255);
        retained.push(Text::new("Retainer 缓存区域", header_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(210, 220, 240);
        retained.push(Text::new(
            "该区域的内容会被缓存。只有在标记为脏或达到刷新周期时才重新绘制。",
            info_style,
        ));

        let mut status_style = LabelStyle::default();
        status_style.text_color = Color32::from_rgb(225, 235, 255);
        status_style.background = Some(Color32::from_rgba_unmultiplied(30, 44, 72, 180));
        status_style.padding = Vec2::new(10.0, 6.0);
        let retainer_status_label_id =
            retained.push(Label::with_style("最近一次刷新：初始化", status_style));

        let mut progress = ProgressBar::new(0.0, 1.0);
        progress.set_value(0.35);
        let retainer_progress_id = retained.push(progress);

        let style = Style::default();
        let frame = Frame::group(&style)
            .with_fill(Some(FRAME_COLORS[0]))
            .with_rounding(CornerRadii::same(18.0))
            .with_stroke(Some(Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(18, 30, 54, 160),
            )));
        let container = FrameContainer::new(frame, Box::new(retained));

        let retainer = RetainerPanel::new(Box::new(container));
        (retainer, retainer_status_label_id, retainer_progress_id)
    }

    fn update_status_label(&mut self, message: impl Into<String>) -> bool {
        let text = message.into();
        if let Some(label) = self
            .runtime
            .scene_mut()
            .widget_mut(self.status_label_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Label>())
        {
            let changed = label.text() != text;
            label.set_text(text);
            changed
        } else {
            false
        }
    }

    fn toggle_retainer_content(&mut self) -> bool {
        let mut changed = false;
        let timestamp = Self::timestamp_string();
        let new_color_index = (self.frame_color_index + 1) % FRAME_COLORS.len();
        let mut status_message = format!("状态：RetainerPanel 已刷新（{timestamp}）");

        {
            let scene = self.runtime.scene_mut();
            if let Some(retainer) = scene
                .widget_mut(self.retainer_id)
                .and_then(|widget| widget.as_any_mut().downcast_mut::<RetainerPanel>())
            {
                if let Some(container) = retainer
                    .content_mut()
                    .as_any_mut()
                    .downcast_mut::<FrameContainer>()
                {
                    let mut frame = *container.frame();
                    frame = frame.with_fill(Some(FRAME_COLORS[new_color_index]));
                    *container.frame_mut() = frame;

                    if let Some(content) =
                        container.content_mut().as_any_mut().downcast_mut::<VBox>()
                    {
                        let mut content_updated = false;
                        if let Some(status) = content
                            .child_mut(self.retainer_status_label_id)
                            .and_then(|widget| widget.as_any_mut().downcast_mut::<Label>())
                        {
                            status.set_text(format!("最近一次刷新：{timestamp}"));
                            content_updated = true;
                        }

                        if let Some(progress) = content
                            .child_mut(self.retainer_progress_id)
                            .and_then(|widget| widget.as_any_mut().downcast_mut::<ProgressBar>())
                        {
                            let progress_value = 0.2 + 0.6 * (new_color_index as f32);
                            progress.set_value(progress_value.min(1.0));
                            content_updated = true;
                        }

                        if !content_updated {
                            // Color change still requires cache invalidation.
                        }
                    }

                    retainer.invalidate();
                    changed = true;
                }
            } else {
                status_message = "状态：未找到 RetainerPanel".to_string();
            }
        }

        if changed {
            self.frame_color_index = new_color_index;
        }

        changed |= self.update_status_label(status_message);
        changed
    }

    fn request_capture(&mut self) -> bool {
        let path = Self::next_capture_path();
        let mut capture = None;
        let message = {
            let scene = self.runtime.scene_mut();
            if let Some(retainer) = scene
                .widget_mut(self.retainer_id)
                .and_then(|widget| widget.as_any_mut().downcast_mut::<RetainerPanel>())
            {
                if let Some(mesh) = retainer.cached_mesh() {
                    let bounds = retainer.bounds();
                    capture = Some((mesh, bounds));
                    format!("状态：已创建导出请求 -> {}", path.display())
                } else {
                    "状态：缓存为空，等待下一帧渲染".to_string()
                }
            } else {
                "状态：RetainerPanel 不可用".to_string()
            }
        };

        if let Some((mesh, bounds)) = capture {
            self.pending_captures.push(RetainerCaptureRequest {
                mesh,
                bounds,
                path: path.clone(),
            });
        }

        self.update_status_label(message)
    }

    fn timestamp_string() -> String {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(duration) => {
                let secs = duration.as_secs();
                let millis = duration.subsec_millis();
                format!("{secs}.{millis:03}s")
            }
            Err(_) => "未知时间".to_string(),
        }
    }

    fn next_capture_path() -> PathBuf {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(duration) => {
                let secs = duration.as_secs();
                let millis = duration.subsec_millis();
                PathBuf::from(format!(
                    "retainer_captures/retainer_{secs:010}_{millis:03}.png"
                ))
            }
            Err(_) => PathBuf::from("retainer_captures/retainer_unknown.png"),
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

    pub fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut ui_changed = false;
        for (id, event) in &frame.button_events {
            if *id == self.capture_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.request_capture();
            } else if *id == self.invalidate_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.toggle_retainer_content();
            }
        }

        if ui_changed {
            self.render(size)
        } else {
            frame.mesh
        }
    }

    pub fn take_actions(&mut self) -> Vec<DemoAction> {
        self.pending_captures
            .drain(..)
            .map(|request| DemoAction::SaveRetainerCapture {
                mesh: request.mesh,
                bounds: request.bounds,
                path: request.path,
            })
            .collect()
    }
}

impl DemoUi for RetainerPanelUi {
    fn init() -> Self {
        Self::new()
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        RetainerPanelUi::font_atlas(self)
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        RetainerPanelUi::apply_input(self, input);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        RetainerPanelUi::update(self, size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        RetainerPanelUi::process_frame(self, frame, size)
    }

    fn take_actions(&mut self) -> Vec<DemoAction> {
        RetainerPanelUi::take_actions(self)
    }
}
