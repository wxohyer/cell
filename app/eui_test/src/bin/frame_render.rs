use eui::{
    Frame, FrameContainer, FrameNinePatch, FrameRenderMode, Label, LabelStyle, Margin, Panel,
    SegmentedControl, SegmentedEvent, SizeBox, Text, TextStyle, UiFrame, UiRuntime, VBox, WidgetId,
};
use eui_test::runtime::{self, DemoUi};
use input::UiInputFrame;
use log::{error, warn};
use math::{Color32, CornerRadii, Stroke, UiMesh, Vec2};
use render::altas::TextureAtlas;
use render::{RenderContext, UiDebugMode, UiMeshRenderer};
use wgpu::{TextureFormat, TextureUsages};

fn main() {
    runtime::run_app::<FrameRenderUi>("Frame 渲染模式演示", (960, 640));
}

struct FrameRenderUi {
    runtime: UiRuntime,
    segmented_id: WidgetId,
    status_label_id: WidgetId,
    preview_container_id: WidgetId,
    current_mode: FramePreviewMode,
    nine_patch: Option<FrameNinePatch>,
    ui_atlas: Option<TextureAtlas>,
}

impl FrameRenderUi {
    fn init_ui() -> (UiRuntime, WidgetId, WidgetId, WidgetId) {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../../eui/assets/fonts/simsun.ttf"));

        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(18.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 30.0;
        title_style.color = Color32::from_rgb(232, 240, 255);
        root.push(Text::new("Frame 渲染模式测试", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(186, 198, 220);
        root.push(Text::new(
            "演示 Frame 的常规填充与九宫格贴图渲染模式，可观察边框、阴影以及发光效果。",
            info_style,
        ));

        let segmented_options = [
            FramePreviewMode::Standard.label(),
            FramePreviewMode::NinePatch.label(),
            FramePreviewMode::Hidden.label(),
        ];
        let segmented_id = root.push(SegmentedControl::new(segmented_options));

        let mut status_style = LabelStyle::default();
        status_style.text_color = Color32::from_rgb(210, 220, 244);
        status_style.font_size = 16.0;
        let status_label_id = root.push(Label::with_style("", status_style));

        let mut preview_column = VBox::new();
        preview_column.set_spacing(8.0);
        let mut preview_label_style = LabelStyle::default();
        preview_label_style.text_color = Color32::from_rgb(226, 234, 252);
        preview_label_style.font_size = 18.0;
        preview_column.add_child(Box::new(Label::with_style("示例内容", preview_label_style)));
        let mut secondary_style = LabelStyle::default();
        secondary_style.text_color = Color32::from_rgb(188, 202, 226);
        secondary_style.font_size = 15.0;
        preview_column.add_child(Box::new(Label::with_style(
            "调整上方模式切换按钮以观察差异。",
            secondary_style,
        )));

        let mut preview_box = SizeBox::new();
        preview_box.set_min_width(Some(280.0));
        preview_box.set_min_height(Some(180.0));
        preview_box.set_child(Box::new(preview_column));

        let preview_frame = Self::standard_frame();
        let preview_container = FrameContainer::new(preview_frame, Box::new(preview_box));
        let preview_container_id = root.add_child(Box::new(preview_container));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);
        (runtime, segmented_id, status_label_id, preview_container_id)
    }

    fn standard_frame() -> Frame {
        Frame::none()
            .with_inner_margin(Margin::symmetric(24.0, 20.0))
            .with_rounding(CornerRadii::same(18.0))
            .with_fill(Some(Color32::from_rgb(40, 56, 88)))
            .with_stroke(Some(Stroke::new(1.5, Color32::from_rgb(84, 130, 204))))
            .with_shadow(eui::Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 0.0,
                blur: 22.0,
                color: Color32::from_rgba_unmultiplied(8, 12, 28, 120),
            })
    }

    fn nine_patch_frame(patch: FrameNinePatch) -> Frame {
        Frame::none()
            .with_inner_margin(Margin::symmetric(28.0, 28.0))
            .with_render_mode(FrameRenderMode::NinePatch(patch))
    }

    fn hidden_frame() -> Frame {
        Frame::none().with_inner_margin(Margin::symmetric(28.0, 24.0))
    }

    fn apply_preview_mode(&mut self, mode: FramePreviewMode) -> bool {
        let Some(container) = self
            .runtime
            .scene_mut()
            .widget_mut(self.preview_container_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<FrameContainer>())
        else {
            return false;
        };

        let mut updated = false;
        match mode {
            FramePreviewMode::Standard => {
                *container.frame_mut() = Self::standard_frame();
                updated = true;
            }
            FramePreviewMode::NinePatch => {
                if let Some(patch) = self.nine_patch {
                    *container.frame_mut() = Self::nine_patch_frame(patch);
                    updated = true;
                } else {
                    warn!("九宫格贴图尚未准备，保持当前样式");
                }
            }
            FramePreviewMode::Hidden => {
                *container.frame_mut() = Self::hidden_frame();
                updated = true;
            }
        }

        updated
    }

    fn update_status_label(&mut self) -> bool {
        let Some(label) = self
            .runtime
            .scene_mut()
            .widget_mut(self.status_label_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Label>())
        else {
            return false;
        };
        let text = match self.current_mode {
            FramePreviewMode::Standard => "当前模式：常规渲染".to_string(),
            FramePreviewMode::NinePatch => {
                if self.nine_patch.is_some() {
                    "当前模式：九宫格渲染".to_string()
                } else {
                    "当前模式：九宫格渲染（贴图加载中）".to_string()
                }
            }
            FramePreviewMode::Hidden => "当前模式：无边框".to_string(),
        };
        label.set_text(text);
        true
    }

    fn generate_nine_patch_texture(size: u32) -> Vec<u8> {
        let mut data = vec![0u8; (size * size * 4) as usize];
        let half = size as f32 / 2.0;
        let inner_half = half - NINE_PATCH_BORDER;
        let radius = NINE_PATCH_RADIUS.min(inner_half - 1.0);
        let glow_extent = NINE_PATCH_BORDER.max(1.0);

        let fill_color = [58.0, 96.0, 172.0];
        let border_color = [92.0, 148.0, 224.0];
        let glow_color = [132.0, 180.0, 255.0];

        for y in 0..size {
            for x in 0..size {
                let idx = ((y * size + x) * 4) as usize;
                let px = x as f32 + 0.5 - half;
                let py = y as f32 + 0.5 - half;
                let dist = sdf_round_rect(px, py, inner_half, radius);

                let (rgb, alpha) = if dist <= -1.0 {
                    (fill_color, 238.0)
                } else if dist < 0.0 {
                    let t = (-dist).clamp(0.0, 1.0);
                    let mixed = mix_color(border_color, fill_color, t * 0.7);
                    (mixed, 230.0)
                } else {
                    let glow_t = (dist / glow_extent).clamp(0.0, 1.0);
                    let intensity = (1.0 - glow_t).powf(2.4);
                    let mut color = [0.0; 3];
                    for i in 0..3 {
                        color[i] = glow_color[i] * intensity;
                    }
                    (color, 180.0 * intensity)
                };

                data[idx] = rgb[0].round().clamp(0.0, 255.0) as u8;
                data[idx + 1] = rgb[1].round().clamp(0.0, 255.0) as u8;
                data[idx + 2] = rgb[2].round().clamp(0.0, 255.0) as u8;
                data[idx + 3] = alpha.round().clamp(0.0, 255.0) as u8;
            }
        }

        data
    }
}

impl DemoUi for FrameRenderUi {
    fn init() -> Self {
        let (runtime, segmented_id, status_label_id, preview_container_id) = Self::init_ui();
        let mut ui = Self {
            runtime,
            segmented_id,
            status_label_id,
            preview_container_id,
            current_mode: FramePreviewMode::Standard,
            nine_patch: None,
            ui_atlas: None,
        };
        let _ = ui.update_status_label();
        ui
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
        for (id, event) in &frame.segmented_events {
            if *id == self.segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    if let Some(mode) = FramePreviewMode::from_index(*index) {
                        if mode != self.current_mode {
                            self.current_mode = mode;
                            ui_changed |= self.apply_preview_mode(mode);
                            ui_changed |= self.update_status_label();
                        }
                    }
                }
            }
        }

        if ui_changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn prepare_renderer(&mut self, renderer: &mut UiMeshRenderer, ctx: &RenderContext) {
        let texture_size = (NINE_PATCH_SIZE, NINE_PATCH_SIZE);
        let data = Self::generate_nine_patch_texture(NINE_PATCH_SIZE);
        match TextureAtlas::new(
            ctx.device(),
            TextureFormat::Rgba8Unorm,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            ATLAS_PAGE_SIZE,
            1,
        ) {
            Ok(mut atlas) => {
                match atlas.insert_rgba8(
                    ctx.device(),
                    ctx.queue(),
                    "frame_nine_patch",
                    texture_size.0,
                    texture_size.1,
                    &data,
                ) {
                    Ok(entry) => {
                        let page_index = entry.page as usize;
                        if let Some(page) = atlas.pages.get(page_index) {
                            let view = page
                                .texture
                                .create_view(&wgpu::TextureViewDescriptor::default());
                            renderer.update_ui_atlas_view(ctx, view, page.size);
                            let texture_size = Vec2::new(entry.rect.2 as f32, entry.rect.3 as f32);
                            let border = Margin::same(NINE_PATCH_BORDER);
                            let patch = FrameNinePatch::new(entry.uv, texture_size, border)
                                .with_overdraw(border);
                            self.nine_patch = Some(patch);
                            self.ui_atlas = Some(atlas);
                            if self.current_mode == FramePreviewMode::NinePatch {
                                let _ = self.apply_preview_mode(FramePreviewMode::NinePatch);
                                let _ = self.update_status_label();
                            }
                        } else {
                            error!("atlas page index {} out of range", page_index);
                            self.ui_atlas = Some(atlas);
                        }
                    }
                    Err(err) => error!("failed to insert nine-patch texture: {err:?}"),
                }
            }
            Err(err) => error!("failed to create texture atlas: {err:?}"),
        }
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        UiDebugMode::Normal
    }
}

fn sdf_round_rect(x: f32, y: f32, half: f32, radius: f32) -> f32 {
    let k = half - radius;
    let ax = (x.abs() - k).max(0.0);
    let ay = (y.abs() - k).max(0.0);
    let outside = (ax * ax + ay * ay).sqrt();
    let inside = (x.abs() - k).max(y.abs() - k).min(0.0);
    outside + inside - radius
}

fn mix_color(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let clamped = t.clamp(0.0, 1.0);
    [
        a[0] * (1.0 - clamped) + b[0] * clamped,
        a[1] * (1.0 - clamped) + b[1] * clamped,
        a[2] * (1.0 - clamped) + b[2] * clamped,
    ]
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FramePreviewMode {
    Standard,
    NinePatch,
    Hidden,
}

impl FramePreviewMode {
    fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Standard),
            1 => Some(Self::NinePatch),
            2 => Some(Self::Hidden),
            _ => None,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            FramePreviewMode::Standard => "常规渲染",
            FramePreviewMode::NinePatch => "九宫格渲染",
            FramePreviewMode::Hidden => "无边框",
        }
    }
}

const ATLAS_PAGE_SIZE: (u32, u32) = (256, 256);
const NINE_PATCH_SIZE: u32 = 96;
const NINE_PATCH_BORDER: f32 = 18.0;
const NINE_PATCH_RADIUS: f32 = 14.0;
