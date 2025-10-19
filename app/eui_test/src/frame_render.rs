use crate::runtime::DemoUi;
use eui::{
    Frame, FrameContainer, FrameNineSlice, Margin, Panel, SegmentedControl, SegmentedEvent,
    SizeBox, UiFrame, UiRuntime, VBox, Widget, WidgetId,
};
use input::UiInputFrame;
use math::{Color32, UiMesh, Vec2};
use render::altas::TextureAtlas;
use render::core::context::RenderContext;
use render::{UiDebugMode, UiMeshRenderer};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FramePreviewMode {
    None,
    Solid,
    NineSlice,
}

struct NineSliceImage {
    pixels: Vec<u8>,
    size: (u32, u32),
    glow: f32,
}

pub struct FrameRenderUi {
    runtime: UiRuntime,
    mode_segmented_id: WidgetId,
    render_mode_segmented_id: WidgetId,
    preview_id: WidgetId,
    status_label_id: WidgetId,
    render_status_label_id: WidgetId,
    current_mode: FramePreviewMode,
    current_render_mode: UiDebugMode,
    normal_frame: Frame,
    textured_frame: Frame,
    none_frame: Frame,
    slice_image: NineSliceImage,
}

impl FrameRenderUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let slice_image = build_nine_slice_image();

        let mut root = Panel::new();
        root.set_padding(32.0);
        root.set_spacing(20.0);

        let mut title = eui::TextStyle::default();
        title.font_size = 30.0;
        title.color = Color32::from_rgb(230, 236, 248);
        root.push(eui::Text::new("Frame 渲染模式预览", title));

        let mut info = eui::TextStyle::default();
        info.font_size = 16.0;
        info.color = Color32::from_rgb(180, 192, 210);
        root.push(eui::Text::new(
            "在下面选择不同的渲染方式，比较常规填充与九宫格贴图效果。",
            info,
        ));

        let mut segmented = SegmentedControl::new(["无渲染", "常规渲染", "九宫渲染"]);
        if let Some(segment) = segmented.segments().get(1) {
            segmented.set_selected(segment.id);
        }
        let mode_segmented_id = root.push(segmented);

        let status_label_id = root.push(eui::Label::new("当前模式：常规渲染"));

        let mut render_segmented =
            SegmentedControl::new(["常规渲染", "线框渲染", "常规+线框渲染"]);
        if let Some(segment) = render_segmented.segments().get(0) {
            render_segmented.set_selected(segment.id);
        }
        let render_mode_segmented_id = root.push(render_segmented);

        let render_status_label_id =
            root.push(eui::Label::new("渲染管线：常规渲染 (标准填充)"));

        let mut preview_content = VBox::new();
        preview_content.set_spacing(12.0);
        let mut heading_style = eui::LabelStyle::default();
        heading_style.font_size = 20.0;
        heading_style.text_color = Color32::from_rgb(230, 236, 248);
        preview_content.push(eui::Label::with_style("Frame 容器", heading_style));

        let mut body_style = eui::LabelStyle::default();
        body_style.font_size = 16.0;
        body_style.text_color = Color32::from_rgb(198, 206, 224);
        body_style.background = None;
        body_style.border_width = 0.0;
        preview_content.push(eui::Label::with_style(
            "常规模式使用纯色填充与描边，九宫格模式通过贴图实现发光与阴影。",
            body_style,
        ));

        let mut preview_box = SizeBox::new();
        preview_box.set_padding(Vec2::new(18.0, 18.0));
        preview_box.set_min_height(Some(220.0));
        preview_box.set_child(Box::new(preview_content));

        let normal_frame = Frame::window(&eui::Style::default());
        let base_frame = Frame::none()
            .with_inner_margin(Margin::symmetric(20.0, 24.0))
            .with_outer_margin(Margin::same(12.0));
        let textured_frame = base_frame;
        let none_frame = base_frame;

        let preview_container = FrameContainer::new(normal_frame, Box::new(preview_box));
        let preview_id = preview_container.id();
        root.add_child(Box::new(preview_container));

        let scene = eui::UiScene::with_font(root, font);
        let mut ui = Self {
            runtime: UiRuntime::new(scene),
            mode_segmented_id,
            render_mode_segmented_id,
            preview_id,
            status_label_id,
            render_status_label_id,
            current_mode: FramePreviewMode::Solid,
            current_render_mode: UiDebugMode::Normal,
            normal_frame,
            textured_frame,
            none_frame,
            slice_image,
        };

        ui.apply_mode();
        ui.apply_render_mode_label();
        ui
    }

    fn widget_mut<T: 'static>(&mut self, id: WidgetId) -> Option<&mut T> {
        let widget = self.runtime.scene_mut().widget_mut(id)?;
        widget.as_any_mut().downcast_mut::<T>()
    }

    fn apply_mode(&mut self) {
        let target = match self.current_mode {
            FramePreviewMode::None => self.none_frame,
            FramePreviewMode::Solid => self.normal_frame,
            FramePreviewMode::NineSlice => self.textured_frame,
        };
        if let Some(container) = self.widget_mut::<FrameContainer>(self.preview_id) {
            if container.frame() != &target {
                *container.frame_mut() = target;
            }
        }

        let label = match self.current_mode {
            FramePreviewMode::None => "当前模式：无渲染 (不绘制背景)",
            FramePreviewMode::Solid => "当前模式：常规渲染 (填充 + 描边)",
            FramePreviewMode::NineSlice => "当前模式：九宫渲染 (贴图 + 发光)",
        };
        if let Some(label_widget) = self.widget_mut::<eui::Label>(self.status_label_id) {
            if label_widget.text() != label {
                label_widget.set_text(label);
            }
        }
    }

    fn update_mode_from_index(&mut self, index: usize) -> bool {
        let mode = match index {
            0 => FramePreviewMode::None,
            1 => FramePreviewMode::Solid,
            2 => FramePreviewMode::NineSlice,
            _ => return false,
        };
        if self.current_mode != mode {
            self.current_mode = mode;
            self.apply_mode();
            return true;
        }
        false
    }

    fn render_mode_label(mode: UiDebugMode) -> &'static str {
        match mode {
            UiDebugMode::Normal => "常规渲染 (标准填充)",
            UiDebugMode::Wireframe => "线框渲染 (Wireframe)",
            UiDebugMode::Overlay => "常规+线框渲染 (Overlay)",
        }
    }

    fn apply_render_mode_label(&mut self) {
        let mode = self.current_render_mode;
        if let Some(label_widget) = self.widget_mut::<eui::Label>(self.render_status_label_id) {
            let label = format!("渲染管线：{}", Self::render_mode_label(mode));
            if label_widget.text() != label {
                label_widget.set_text(label);
            }
        }
    }

    fn update_render_mode_from_index(&mut self, index: usize) -> bool {
        let mode = match index {
            0 => UiDebugMode::Normal,
            1 => UiDebugMode::Wireframe,
            2 => UiDebugMode::Overlay,
            _ => return false,
        };

        if self.current_render_mode != mode {
            self.current_render_mode = mode;
            self.apply_render_mode_label();
            return true;
        }

        false
    }
}

impl DemoUi for FrameRenderUi {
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
        let mut changed = false;
        for (id, event) in &frame.segmented_events {
            if *id == self.mode_segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    changed |= self.update_mode_from_index(*index);
                }
            } else if *id == self.render_mode_segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    changed |= self.update_render_mode_from_index(*index);
                }
            }
        }

        if changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        self.current_render_mode
    }

    fn setup_renderer(&mut self, renderer: &mut UiMeshRenderer, ctx: &RenderContext) {
        const ATLAS_SIZE: (u32, u32) = (128, 128);
        let mut atlas = TextureAtlas::new(
            ctx.device(),
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            ATLAS_SIZE,
            1,
        )
        .expect("failed to create texture atlas");

        let entry = atlas
            .insert_rgba8(
                ctx.device(),
                ctx.queue(),
                "frame_preview",
                self.slice_image.size.0,
                self.slice_image.size.1,
                &self.slice_image.pixels,
            )
            .expect("failed to insert frame texture into atlas");

        let page = &atlas.pages[entry.page as usize];
        let (atlas_width, atlas_height) = page.size;
        let mut atlas_pixels = vec![0u8; (atlas_width * atlas_height * 4) as usize];
        for y in 0..self.slice_image.size.1 {
            for x in 0..self.slice_image.size.0 {
                let src = ((y * self.slice_image.size.0 + x) * 4) as usize;
                let dst = (((entry.rect.1 + y) * atlas_width + (entry.rect.0 + x)) * 4) as usize;
                atlas_pixels[dst..dst + 4].copy_from_slice(&self.slice_image.pixels[src..src + 4]);
            }
        }

        renderer.update_ui_atlas(ctx, atlas_width, atlas_height, &atlas_pixels);

        let glow = self.slice_image.glow;
        let rect_x = entry.rect.0 as f32;
        let rect_y = entry.rect.1 as f32;
        let rect_w = entry.rect.2 as f32;
        let rect_h = entry.rect.3 as f32;
        let atlas_w = atlas_width as f32;
        let atlas_h = atlas_height as f32;

        let u0 = entry.uv[0];
        let v0 = entry.uv[1];
        let u3 = entry.uv[2];
        let v3 = entry.uv[3];
        let u1 = (rect_x + glow) / atlas_w;
        let u2 = (rect_x + rect_w - glow) / atlas_w;
        let v1 = (rect_y + glow) / atlas_h;
        let v2 = (rect_y + rect_h - glow) / atlas_h;

        let slice = FrameNineSlice::new(
            entry.page,
            [u0, u1, u2, u3],
            [v0, v1, v2, v3],
            Margin::same(glow),
            Color32::from_rgba_unmultiplied(255, 255, 255, 255),
        );

        self.textured_frame = Frame::none()
            .with_inner_margin(Margin::symmetric(20.0, 24.0))
            .with_outer_margin(Margin::same(12.0))
            .with_nine_slice(slice);

        if self.current_mode == FramePreviewMode::NineSlice {
            self.apply_mode();
        }
    }
}

fn build_nine_slice_image() -> NineSliceImage {
    const PATCH_SIZE: u32 = 96;
    const GLOW: f32 = 16.0;

    let mut pixels = vec![0u8; (PATCH_SIZE * PATCH_SIZE * 4) as usize];

    let inner_min = GLOW;
    let inner_max = PATCH_SIZE as f32 - GLOW;

    for y in 0..PATCH_SIZE {
        for x in 0..PATCH_SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let dx = if fx < inner_min {
                inner_min - fx
            } else if fx > inner_max {
                fx - inner_max
            } else {
                0.0
            };
            let dy = if fy < inner_min {
                inner_min - fy
            } else if fy > inner_max {
                fy - inner_max
            } else {
                0.0
            };
            let dist = dx.max(dy);
            let glow_t = (dist / GLOW).clamp(0.0, 1.0);
            let glow_strength = 1.0 - glow_t;

            let base_r = 58.0 + 40.0 * glow_strength;
            let base_g = 82.0 + 54.0 * glow_strength;
            let base_b = 132.0 + 70.0 * glow_strength;
            let alpha = if dist <= 0.0 {
                240.0
            } else {
                200.0 * glow_strength.powf(1.4)
            };

            let idx = ((y * PATCH_SIZE + x) * 4) as usize;
            pixels[idx] = base_r.clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = base_g.clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = base_b.clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = alpha.clamp(0.0, 255.0) as u8;
        }
    }

    NineSliceImage {
        pixels,
        size: (PATCH_SIZE, PATCH_SIZE),
        glow: GLOW,
    }
}
