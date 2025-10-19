use eui::{
    Frame, FrameContainer, FrameNinePatch, FrameRenderMode, Label, Margin, Panel, SegmentedControl,
    SegmentedEvent, Shadow, SizeBox, Style, UiFrame, UiRuntime, UiScene, VBox, WidgetId,
};
use eui_test::runtime::{DemoUi, run_app};
use input::UiInputFrame;
use math::{Color32, Vec2};
use render::UiMeshRenderer;
use render::altas::TextureAtlas;
use render::core::context::RenderContext;
use wgpu::TextureUsages;

const NINE_SLICE_TEXTURE_SIZE: u32 = 128;
const NINE_SLICE_PADDING: f32 = 20.0;
const NINE_SLICE_BORDER: f32 = 16.0;

struct FrameRenderDemo {
    runtime: UiRuntime,
    mode_selector_id: WidgetId,
    status_label_id: WidgetId,
    frame_container_id: WidgetId,
    mode: FrameMode,
    nine_patch: Option<FrameNinePatch>,
    atlas: Option<TextureAtlas>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FrameMode {
    Hidden,
    Standard,
    NineSlice,
}

impl FrameMode {
    fn from_index(index: usize) -> Self {
        match index {
            0 => FrameMode::Hidden,
            1 => FrameMode::Standard,
            _ => FrameMode::NineSlice,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            FrameMode::Hidden => "隐藏边框",
            FrameMode::Standard => "常规渲染",
            FrameMode::NineSlice => "九宫格渲染",
        }
    }
}

impl FrameRenderDemo {
    fn new() -> Self {
        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(18.0);

        root.push(Label::new("Frame 渲染模式测试"));
        root.push(Label::new("点击下方选项切换不同的 Frame 渲染方式。"));

        let mut segmented = SegmentedControl::new(["隐藏边框", "常规渲染", "九宫格渲染"]);
        if let Some(default_segment) = segmented.segments().get(1).map(|segment| segment.id) {
            segmented.set_selected(default_segment);
        }
        let mode_selector_id = root.push(segmented);

        let mut content = VBox::new();
        content.set_spacing(12.0);
        let status_label_id = content.push(Label::new("当前模式：常规渲染"));
        content.push(Label::new(
            "拖动窗口尺寸或切换模式，观察 Frame 在不同渲染策略下的表现。",
        ));

        let mut size_box = SizeBox::new();
        size_box.set_padding(Vec2::new(28.0, 24.0));
        size_box.set_min_width(Some(320.0));
        size_box.set_min_height(Some(200.0));
        size_box.set_child(Box::new(content));

        let style = Style::default();
        let frame = Frame::window(&style);
        let frame_container = FrameContainer::new(frame, Box::new(size_box));
        let frame_container_id = root.push(frame_container);

        let runtime = UiRuntime::new(UiScene::new(root));
        let mut demo = Self {
            runtime,
            mode_selector_id,
            status_label_id,
            frame_container_id,
            mode: FrameMode::Standard,
            nine_patch: None,
            atlas: None,
        };
        demo.apply_mode();
        demo
    }

    fn apply_mode(&mut self) {
        let mut label_suffix = String::new();
        if matches!(self.mode, FrameMode::NineSlice) && self.nine_patch.is_none() {
            label_suffix.push_str("（贴图未加载，使用常规渲染）");
        }

        if let Some(container) = self.widget_mut::<FrameContainer>(self.frame_container_id) {
            let style = Style::default();
            let new_frame = match self.mode {
                FrameMode::Hidden => Frame::none()
                    .with_inner_margin(Margin::same(12.0))
                    .with_shadow(Shadow::NONE),
                FrameMode::Standard => Frame::window(&style),
                FrameMode::NineSlice => {
                    if let Some(patch) = self.nine_patch {
                        Frame::window(&style)
                            .with_render_mode(FrameRenderMode::NineSlice(patch))
                            .with_fill(None)
                            .with_stroke(None)
                            .with_shadow(Shadow::NONE)
                    } else {
                        Frame::window(&style)
                    }
                }
            };
            *container.frame_mut() = new_frame;
        }

        let status_text = format!("当前模式：{}{}", self.mode.label(), label_suffix);
        self.set_label_text(self.status_label_id, status_text);
    }

    fn widget_mut<T: 'static>(&mut self, id: WidgetId) -> Option<&mut T> {
        let widget = self.runtime.scene_mut().widget_mut(id)?;
        widget.as_any_mut().downcast_mut::<T>()
    }

    fn set_label_text(&mut self, id: WidgetId, text: impl Into<String>) {
        if let Some(label) = self.widget_mut::<Label>(id) {
            let new_text = text.into();
            if label.text() != new_text {
                label.set_text(new_text);
            }
        }
    }

    fn generate_nine_slice_texture() -> Vec<u8> {
        let size = NINE_SLICE_TEXTURE_SIZE;
        let mut data = vec![0u8; (size * size * 4) as usize];
        let half = (size as f32 - 1.0) * 0.5;
        let inner = half - NINE_SLICE_PADDING;
        let glow_outer = inner + NINE_SLICE_PADDING;
        let border_inner = inner - NINE_SLICE_BORDER;

        for y in 0..size {
            for x in 0..size {
                let idx = ((y * size + x) * 4) as usize;
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5;
                let dx = (fx - half).abs();
                let dy = (fy - half).abs();
                let maxd = dx.max(dy);

                let mut color = [52u8, 62, 92];
                if maxd > border_inner {
                    let t = ((maxd - border_inner) / NINE_SLICE_BORDER).clamp(0.0, 1.0);
                    color = [
                        (52.0 + 48.0 * t) as u8,
                        (62.0 + 60.0 * t) as u8,
                        (92.0 + 80.0 * t) as u8,
                    ];
                }

                let alpha = if maxd <= inner {
                    255
                } else if maxd <= glow_outer {
                    let glow_t = 1.0 - ((maxd - inner) / NINE_SLICE_PADDING);
                    (glow_t.clamp(0.0, 1.0).powf(1.5) * 200.0) as u8
                } else {
                    0
                };

                data[idx] = color[0];
                data[idx + 1] = color[1];
                data[idx + 2] = color[2];
                data[idx + 3] = alpha;
            }
        }

        data
    }
}

impl DemoUi for FrameRenderDemo {
    fn init() -> Self {
        FrameRenderDemo::new()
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

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> math::UiMesh {
        let mut changed = false;
        for (id, event) in &frame.segmented_events {
            if *id == self.mode_selector_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    let new_mode = FrameMode::from_index(*index);
                    if self.mode != new_mode {
                        self.mode = new_mode;
                        changed = true;
                    }
                }
            }
        }

        if changed {
            self.apply_mode();
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn on_renderer_ready(&mut self, ctx: &RenderContext, renderer: &mut UiMeshRenderer) {
        let device = ctx.device();
        let queue = ctx.queue();
        let mut atlas = TextureAtlas::new(
            device,
            wgpu::TextureFormat::Rgba8Unorm,
            TextureUsages::TEXTURE_BINDING,
            (256, 256),
            1,
        )
        .expect("create texture atlas");

        let pixels = Self::generate_nine_slice_texture();
        let entry = atlas
            .insert_rgba8(
                device,
                queue,
                "frame-demo",
                NINE_SLICE_TEXTURE_SIZE,
                NINE_SLICE_TEXTURE_SIZE,
                &pixels,
            )
            .expect("insert frame texture");

        let view = atlas.pages[entry.page as usize]
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        renderer.set_ui_atlas_texture(ctx, view);

        let nine_patch = FrameNinePatch {
            page: entry.page,
            uv_min: Vec2::new(entry.uv[0], entry.uv[1]),
            uv_max: Vec2::new(entry.uv[2], entry.uv[3]),
            image_size: Vec2::new(entry.rect.2 as f32, entry.rect.3 as f32),
            border: Margin::same(NINE_SLICE_BORDER),
            padding: Margin::same(NINE_SLICE_PADDING),
            color: Color32::WHITE,
        };

        self.nine_patch = Some(nine_patch);
        self.atlas = Some(atlas);
        if self.mode == FrameMode::NineSlice {
            self.apply_mode();
        }
    }
}

fn main() {
    run_app::<FrameRenderDemo>("Frame 渲染模式测试", (960, 600));
}
