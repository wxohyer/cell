use crate::runtime::{CaptureRequest, CaptureResult, DemoUi};
use eui::{
    Button, ButtonEvent, Frame, FrameContainer, HBox, Label, Panel, ProgressBar, RetainerPanel,
    RetainerUpdateMode, SegmentedControl, SegmentedEvent, SizeBox, Style, Text, TextStyle, UiFrame,
    UiRuntime, VBox, Widget, WidgetId,
};
use input::UiInputFrame;
use math::{Color32, CornerRadii, UiMesh, Vec2};
use render::UiDebugMode;
use std::path::PathBuf;
use wgpu::Color;

const SNAPSHOT_CLEAR_COLOR: Color = Color {
    r: 0.05,
    g: 0.05,
    b: 0.06,
    a: 1.0,
};

struct ContentVariant {
    title: &'static str,
    description: &'static str,
    progress: f32,
}

const CONTENT_VARIANTS: [ContentVariant; 3] = [
    ContentVariant {
        title: "关卡烘焙任务",
        description: "当前正在生成光照贴图，请保持编辑器运行以完成缓存。",
        progress: 0.35,
    },
    ContentVariant {
        title: "资源导入",
        description: "材质与贴图批量导入中，RetainerPanel 缓存应保持静止。",
        progress: 0.62,
    },
    ContentVariant {
        title: "版本打包",
        description: "构建工件即将完成，等待 RetainerPanel 刷新以记录最终状态。",
        progress: 0.9,
    },
];

/// RetainerPanel 缓存演示 UI。
pub struct RetainerCacheUi {
    runtime: UiRuntime,
    retainer_id: WidgetId,
    content_title_label_id: WidgetId,
    content_message_label_id: WidgetId,
    content_progress_id: WidgetId,
    status_label_id: WidgetId,
    capture_button_id: WidgetId,
    mutate_button_id: WidgetId,
    mode_segmented_id: WidgetId,
    mode_status_label_id: WidgetId,
    pending_captures: Vec<CaptureRequest>,
    capture_counter: usize,
    variant_index: usize,
    update_mode: RetainerUpdateMode,
}

impl RetainerCacheUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(18.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 32.0;
        title_style.color = Color32::from_rgb(230, 238, 255);
        root.push(Text::new("RetainerPanel 缓存演示", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(196, 204, 220);
        root.push(Text::new(
            "点击下面的按钮以切换面板内容或导出当前缓存为 PNG。",
            info_style,
        ));

        let status_label_id = root.push(Label::new("快照状态：尚未保存"));

        let mut actions = HBox::new();
        actions.set_spacing(12.0);
        let mutate_button_id = actions.push(Button::new("更新内容并失效缓存"));
        let capture_button_id = actions.push(Button::new("保存当前缓存为 PNG"));
        root.add_child(Box::new(actions));

        let mode_status_label_id = root.push(Label::new("刷新策略：内容变化时"));
        let mut mode_options = SegmentedControl::new(["始终刷新", "内容变化", "每隔 5 帧"]);
        if let Some(segment) = mode_options.segments().get(1) {
            mode_options.set_selected(segment.id);
        }
        let mode_segmented_id = root.push(mode_options);

        let mut retainer_content = VBox::new();
        retainer_content.set_spacing(10.0);
        retainer_content.set_padding(Vec2::new(12.0, 12.0));

        let mut header_style = TextStyle::default();
        header_style.font_size = 24.0;
        header_style.color = Color32::from_rgb(240, 246, 255);
        let content_title_label_id =
            retainer_content.push(Text::new(CONTENT_VARIANTS[0].title, header_style));

        let mut desc_style = TextStyle::default();
        desc_style.font_size = 16.0;
        desc_style.color = Color32::from_rgb(210, 216, 232);
        let content_message_label_id =
            retainer_content.push(Text::new(CONTENT_VARIANTS[0].description, desc_style));

        let mut progress = ProgressBar::new(0.0, 1.0);
        progress.set_value(CONTENT_VARIANTS[0].progress);
        let content_progress_id = retainer_content.push(progress);

        let mut footer_style = TextStyle::default();
        footer_style.font_size = 14.0;
        footer_style.color = Color32::from_rgb(180, 188, 205);
        retainer_content.push(Text::new(
            "RetainerPanel 缓存了以上内容，导出时不会重新绘制。",
            footer_style,
        ));

        let mut retainer = RetainerPanel::new(Box::new(retainer_content));
        retainer.set_update_mode(RetainerUpdateMode::WhenDirty);
        let retainer_id = retainer.id();

        let mut frame_style = Style::default();
        frame_style.visuals.window.fill = Some(Color32::from_rgb(28, 36, 50));
        frame_style.visuals.window.rounding = CornerRadii::same(18.0);
        frame_style.visuals.window.shadow.offset = Vec2::new(8.0, 10.0);
        frame_style.visuals.window.shadow.blur = 24.0;

        let frame = Frame::window(&frame_style);
        let container = FrameContainer::new(frame, Box::new(retainer));
        let mut retainer_box = SizeBox::new();
        retainer_box.set_padding(Vec2::new(0.0, 0.0));
        retainer_box.set_child(Box::new(container));
        root.add_child(Box::new(retainer_box));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            retainer_id,
            content_title_label_id,
            content_message_label_id,
            content_progress_id,
            status_label_id,
            capture_button_id,
            mutate_button_id,
            mode_segmented_id,
            mode_status_label_id,
            pending_captures: Vec::new(),
            capture_counter: 1,
            variant_index: 0,
            update_mode: RetainerUpdateMode::WhenDirty,
        }
    }

    fn next_capture_path(&self) -> PathBuf {
        PathBuf::from("retainer_snapshots")
            .join(format!("retainer_panel_{:03}.png", self.capture_counter))
    }

    fn request_capture(&mut self) -> bool {
        let mut status_changed = false;
        let (capture, status_text) = {
            let scene = self.runtime.scene_mut();
            match scene.widget_mut(self.retainer_id) {
                Some(widget) => match widget.as_any_mut().downcast_mut::<RetainerPanel>() {
                    Some(retainer) => match retainer.cached_mesh() {
                        Some(mesh) => {
                            let bounds = retainer.bounds();
                            let width = bounds.width().ceil().max(1.0) as u32;
                            let height = bounds.height().ceil().max(1.0) as u32;
                            (Some((mesh, width, height)), Some("正在保存当前缓存……"))
                        }
                        None => (None, Some("缓存尚未生成，无法导出")),
                    },
                    None => (None, Some("未找到 RetainerPanel 控件")),
                },
                None => (None, Some("未找到 RetainerPanel 控件")),
            }
        };

        if let Some(text) = status_text {
            let scene = self.runtime.scene_mut();
            if Self::update_label(scene, self.status_label_id, text) {
                status_changed = true;
            }
        }

        if let Some((mesh, width, height)) = capture {
            let path = self.next_capture_path();
            self.pending_captures.push(CaptureRequest::new(
                mesh,
                width,
                height,
                path.clone(),
                SNAPSHOT_CLEAR_COLOR,
                UiDebugMode::Normal,
            ));
            self.capture_counter += 1;
            status_changed = true;
        }

        status_changed
    }

    fn cycle_content_variant(&mut self) -> bool {
        self.variant_index = (self.variant_index + 1) % CONTENT_VARIANTS.len();
        self.apply_current_variant()
    }

    fn apply_current_variant(&mut self) -> bool {
        let variant = &CONTENT_VARIANTS[self.variant_index];
        let mut changed = false;
        {
            let scene = self.runtime.scene_mut();
            changed |= Self::update_text(scene, self.content_title_label_id, variant.title);
            changed |= Self::update_text(scene, self.content_message_label_id, variant.description);
            if let Some(widget) = scene.widget_mut(self.content_progress_id) {
                if let Some(progress) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                    let before = progress.value();
                    progress.set_value(variant.progress);
                    if (progress.value() - before).abs() > f32::EPSILON {
                        changed = true;
                    }
                }
            }
            if let Some(widget) = scene.widget_mut(self.retainer_id) {
                if let Some(retainer) = widget.as_any_mut().downcast_mut::<RetainerPanel>() {
                    retainer.invalidate();
                    changed = true;
                }
            }
        }
        changed
    }

    fn set_update_mode(&mut self, mode: RetainerUpdateMode) -> bool {
        if self.update_mode == mode {
            return false;
        }
        self.update_mode = mode;
        let mut changed = false;
        {
            let scene = self.runtime.scene_mut();
            if let Some(widget) = scene.widget_mut(self.retainer_id) {
                if let Some(retainer) = widget.as_any_mut().downcast_mut::<RetainerPanel>() {
                    retainer.set_update_mode(mode);
                    retainer.invalidate();
                    changed = true;
                }
            }
            changed |= Self::update_label(scene, self.mode_status_label_id, Self::mode_label(mode));
        }
        changed
    }

    fn mode_label(mode: RetainerUpdateMode) -> String {
        match mode {
            RetainerUpdateMode::Always => "刷新策略：始终刷新".to_string(),
            RetainerUpdateMode::WhenDirty => "刷新策略：内容变化时".to_string(),
            RetainerUpdateMode::Interval(frames) => {
                format!("刷新策略：每隔 {frames} 帧")
            }
        }
    }

    fn update_label(scene: &mut eui::UiScene, id: WidgetId, text: impl Into<String>) -> bool {
        if let Some(widget) = scene.widget_mut(id) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let new_text = text.into();
                if label.text() != new_text {
                    label.set_text(new_text);
                    return true;
                }
            }
        }
        false
    }

    fn update_text(scene: &mut eui::UiScene, id: WidgetId, content: &str) -> bool {
        if let Some(widget) = scene.widget_mut(id) {
            if let Some(text) = widget.as_any_mut().downcast_mut::<Text>() {
                if text.content() != content {
                    text.set_content(content);
                    return true;
                }
            }
        }
        false
    }

    fn mode_from_index(index: usize) -> RetainerUpdateMode {
        match index {
            0 => RetainerUpdateMode::Always,
            1 => RetainerUpdateMode::WhenDirty,
            _ => RetainerUpdateMode::Interval(5),
        }
    }
}

impl DemoUi for RetainerCacheUi {
    fn init() -> Self {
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
        let mut ui_changed = false;

        for (id, event) in &frame.button_events {
            if *id == self.capture_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.request_capture();
            } else if *id == self.mutate_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.cycle_content_variant();
            }
        }

        for (id, event) in &frame.segmented_events {
            if *id == self.mode_segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    let mode = Self::mode_from_index(*index);
                    ui_changed |= self.set_update_mode(mode);
                }
            }
        }

        if ui_changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn take_capture_requests(&mut self) -> Vec<CaptureRequest> {
        std::mem::take(&mut self.pending_captures)
    }

    fn handle_capture_results(&mut self, results: &[CaptureResult]) {
        if results.is_empty() {
            return;
        }
        let message = match results.last().unwrap() {
            CaptureResult::Success { path } => {
                format!("PNG 已保存：{}", path.display())
            }
            CaptureResult::Error { path, message } => {
                format!("导出失败（{}）：{}", path.display(), message)
            }
        };
        let scene = self.runtime.scene_mut();
        Self::update_label(scene, self.status_label_id, message);
    }
}
