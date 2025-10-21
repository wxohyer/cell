use crate::runtime::{DemoCommand, DemoUi};
use eui::{
    Button, ButtonEvent, Label, LabelStyle, Panel, RetainerPanel, RetainerUpdateMode, Text,
    TextStyle, UiFrame, UiRuntime, VBox, Widget, WidgetId,
};
use input::UiInputFrame;
use log::info;
use math::{Color32, CornerRadii, UiMesh, Vec2};
use std::{env, path::PathBuf};

const RETAINER_WIDTH: f32 = 460.0;
const RETAINER_HEIGHT: f32 = 260.0;

/// RetainerPanel 缓存演示界面。
pub struct RetainerTestUi {
    runtime: UiRuntime,
    retainer_id: WidgetId,
    capture_button_id: WidgetId,
    refresh_button_id: WidgetId,
    status_label_id: WidgetId,
    capture_counter: u32,
    pending_commands: Vec<DemoCommand>,
}

impl RetainerTestUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(18.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 32.0;
        title_style.color = Color32::from_rgb(224, 234, 255);
        root.push(Text::new("RetainerPanel 缓存测试", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(190, 198, 220);
        root.push(Text::new(
            "RetainerPanel 会将子界面离屏渲染到纹理中，只在标记为脏或手动请求时刷新。",
            info_style,
        ));

        let (retainer_widget, retainer_id) = Self::build_retainer();
        root.add_child(retainer_widget);

        let mut controls = VBox::new();
        controls.set_spacing(12.0);
        let status_label_id = controls.push(Label::new("状态：等待操作"));
        let capture_button_id = controls.push(Button::new("保存缓存为 PNG"));
        let refresh_button_id = controls.push(Button::new("手动刷新缓存"));
        root.add_child(Box::new(controls));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            retainer_id,
            capture_button_id,
            refresh_button_id,
            status_label_id,
            capture_counter: 1,
            pending_commands: Vec::new(),
        }
    }

    fn build_retainer() -> (Box<dyn Widget>, WidgetId) {
        let mut container = Panel::new();
        container.set_padding(20.0);
        container.set_spacing(14.0);
        {
            let style = container.style_mut();
            style.background = Some(Color32::from_rgb(28, 34, 52));
            style.border_color = Some(Color32::from_rgba_unmultiplied(82, 108, 182, 200));
            style.border_width = 1.0;
            style.corner_radii = CornerRadii::same(18.0);
            style.shadow = None;
        }

        let mut headline_style = TextStyle::default();
        headline_style.font_size = 24.0;
        headline_style.color = Color32::from_rgb(230, 240, 255);
        container.push(Text::new("离屏缓存预览", headline_style));

        let mut desc_style = TextStyle::default();
        desc_style.font_size = 15.0;
        desc_style.color = Color32::from_rgb(188, 198, 226);
        container.push(Text::new(
            "此区域的内容会被一次性绘制到 RetainerPanel 的纹理中，随后复用缓存。",
            desc_style,
        ));

        let mut card_style = LabelStyle::default();
        card_style.background = Some(Color32::from_rgba_unmultiplied(70, 100, 168, 180));
        card_style.padding = Vec2::new(14.0, 10.0);
        card_style.font_size = 16.0;
        card_style.text_color = Color32::from_rgb(235, 242, 255);
        container.push(Label::with_style(
            "小提示：点击下方按钮保存缓存，或强制刷新以重新生成纹理。",
            card_style,
        ));

        let mut detail_style = LabelStyle::default();
        detail_style.background = Some(Color32::from_rgba_unmultiplied(40, 52, 84, 220));
        detail_style.padding = Vec2::new(12.0, 8.0);
        detail_style.font_size = 14.0;
        detail_style.text_color = Color32::from_rgb(208, 216, 240);
        container.push(Label::with_style(
            "缓存包含多种控件：文本、提示卡片以及可定制样式的标签。",
            detail_style,
        ));

        let mut retainer = RetainerPanel::new(Box::new(container));
        retainer.set_clip_content(true);
        retainer.set_update_mode(RetainerUpdateMode::WhenDirty);
        let retainer_id = retainer.id();

        let mut wrapper = eui::layout::SizeBox::new();
        wrapper.set_padding(Vec2::ZERO);
        wrapper.set_width(Some(RETAINER_WIDTH));
        wrapper.set_height(Some(RETAINER_HEIGHT));
        wrapper.set_child(Box::new(retainer));

        (Box::new(wrapper), retainer_id)
    }

    fn set_status_text(&mut self, message: impl Into<String>) -> bool {
        if let Some(widget) = self.runtime.scene_mut().widget_mut(self.status_label_id) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let new_text = format!("状态：{}", message.into());
                if label.text() != new_text {
                    label.set_text(new_text);
                    return true;
                }
            }
        }
        false
    }

    fn queue_capture(&mut self) -> Result<PathBuf, String> {
        let (mesh, width, height) = {
            let Some(widget) = self.runtime.scene_mut().widget_mut(self.retainer_id) else {
                return Err("未找到 RetainerPanel".into());
            };
            let Some(retainer) = widget.as_any_mut().downcast_mut::<RetainerPanel>() else {
                return Err("目标控件不是 RetainerPanel".into());
            };
            let bounds = retainer.bounds();
            let size = bounds.size();
            let width = size.x.round().max(1.0) as u32;
            let height = size.y.round().max(1.0) as u32;
            let mesh = retainer.cached_mesh();
            (mesh, width, height)
        };
        if width == 0 || height == 0 {
            return Err("RetainerPanel 的尺寸为零".into());
        }
        if mesh.is_empty() {
            return Err("缓存尚未生成，请等待一帧后重试".into());
        }
        let atlas = self.runtime.font_atlas();
        let filename = format!("retainer_capture_{:03}.png", self.capture_counter);
        self.capture_counter += 1;
        let base_dir = env::current_dir().unwrap_or_else(|_| env::temp_dir());
        let path = base_dir.join(filename);
        self.pending_commands.push(DemoCommand::SaveRetainerCache {
            path: path.clone(),
            mesh,
            size: (width, height),
            font_atlas: atlas,
        });
        Ok(path)
    }

    fn invalidate_retainer(&mut self) -> Result<(), String> {
        let Some(widget) = self.runtime.scene_mut().widget_mut(self.retainer_id) else {
            return Err("未找到 RetainerPanel".into());
        };
        let Some(retainer) = widget.as_any_mut().downcast_mut::<RetainerPanel>() else {
            return Err("目标控件不是 RetainerPanel".into());
        };
        retainer.invalidate();
        Ok(())
    }
}

impl DemoUi for RetainerTestUi {
    fn init() -> Self
    where
        Self: Sized,
    {
        Self::new()
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut needs_rerender = false;
        for (id, event) in &frame.button_events {
            if *id == self.capture_button_id && matches!(event, ButtonEvent::Clicked) {
                match self.queue_capture() {
                    Ok(path) => {
                        info!("RetainerPanel 缓存已保存到 {}", path.display());
                        if self.set_status_text(format!("缓存已保存到 {}", path.display())) {
                            needs_rerender = true;
                        }
                    }
                    Err(err) => {
                        if self.set_status_text(format!("保存失败：{}", err)) {
                            needs_rerender = true;
                        }
                    }
                }
            } else if *id == self.refresh_button_id && matches!(event, ButtonEvent::Clicked) {
                match self.invalidate_retainer() {
                    Ok(()) => {
                        needs_rerender = true;
                        let _ = self.set_status_text("已请求刷新缓存");
                    }
                    Err(err) => {
                        if self.set_status_text(format!("刷新失败：{}", err)) {
                            needs_rerender = true;
                        }
                    }
                }
            }
        }

        if needs_rerender {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn take_commands(&mut self) -> Vec<DemoCommand> {
        std::mem::take(&mut self.pending_commands)
    }
}
