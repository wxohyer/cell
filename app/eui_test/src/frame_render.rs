use crate::runtime::DemoUi;
use eui::{
    Button, ButtonEvent, Frame, FrameContainer, FrameNineSlice, Margin, Panel, SegmentedControl,
    SegmentedEvent, SizeBox, Style, UiFrame, UiRuntime, VBox, Widget, WidgetId,
};
use image::{Rgba, RgbaImage};
use input::UiInputFrame;
use math::{Color32, UiMesh, Vec2};
use render::altas::{TextureAtlas, generate_ui_gradient_images, generate_ui_sdf_images};
use render::core::context::RenderContext;
use render::{UiDebugMode, UiMeshRenderer};
use std::collections::HashMap;
use std::env;
use std::path::PathBuf;

const ATLAS_SIZE: (u32, u32) = (512, 512);
const ATLAS_EXPORT_FILENAME: &str = "frame_ui_atlas.png";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FramePreviewMode {
    None,
    Solid,
    NineSlice,
}

struct NineSliceImage {
    image: RgbaImage,
    expand: Margin,
    u_splits: [f32; 4],
    v_splits: [f32; 4],
}

pub struct FrameRenderUi {
    runtime: UiRuntime,
    mode_segmented_id: WidgetId,
    render_mode_segmented_id: WidgetId,
    preview_id: WidgetId,
    status_label_id: WidgetId,
    render_status_label_id: WidgetId,
    save_button_id: WidgetId,
    save_status_label_id: WidgetId,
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

        let mut render_segmented = SegmentedControl::new(["常规渲染", "线框渲染", "常规+线框渲染"]);
        if let Some(segment) = render_segmented.segments().get(0) {
            render_segmented.set_selected(segment.id);
        }
        let render_mode_segmented_id = root.push(render_segmented);

        let render_status_label_id = root.push(eui::Label::new("渲染管线：常规渲染 (标准填充)"));

        root.push(eui::Label::new("图集工具：导出当前九宫格贴图用于校准"));
        let save_button_id = root.push(Button::new("保存 UI 图集 PNG"));
        let save_status_label_id = root.push(eui::Label::new("尚未保存图集"));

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
            save_button_id,
            save_status_label_id,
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

    fn update_save_status_label(&mut self, text: &str) {
        if let Some(label_widget) = self.widget_mut::<eui::Label>(self.save_status_label_id) {
            if label_widget.text() != text {
                label_widget.set_text(text);
            }
        }
    }

    fn save_current_atlas(&self) -> Result<PathBuf, String> {
        let output_dir = env::current_dir().map_err(|err| format!("获取当前目录失败：{err}"))?;
        let path = output_dir.join(ATLAS_EXPORT_FILENAME);
        self.slice_image
            .image
            .save(&path)
            .map_err(|err| format!("保存图集失败：{err}"))?;
        Ok(path)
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

        for (id, event) in &frame.button_events {
            if *id == self.save_button_id && matches!(event, ButtonEvent::Clicked) {
                let message = match self.save_current_atlas() {
                    Ok(path) => format!("图集已保存：{}", path.display()),
                    Err(err) => err,
                };
                self.update_save_status_label(&message);
                changed = true;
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
        let mut atlas = TextureAtlas::new(
            ctx.device(),
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            ATLAS_SIZE,
            1,
        )
        .expect("failed to create texture atlas");

        let image = &self.slice_image.image;
        let entry = atlas
            .insert_rgba8(
                ctx.device(),
                ctx.queue(),
                "frame_preview",
                image.width(),
                image.height(),
                image.as_raw(),
            )
            .expect("failed to insert frame texture into atlas");

        let page = &atlas.pages[entry.page as usize];
        let (atlas_width, atlas_height) = page.size;
        let mut atlas_pixels = vec![0u8; (atlas_width * atlas_height * 4) as usize];
        let rect = entry.rect;
        let row_bytes = image.width() as usize * 4;
        let raw = image.as_raw();
        for row in 0..image.height() as usize {
            let src_offset = row * row_bytes;
            let dst_offset =
                (((rect.1 as usize + row) * atlas_width as usize + rect.0 as usize) * 4) as usize;
            atlas_pixels[dst_offset..dst_offset + row_bytes]
                .copy_from_slice(&raw[src_offset..src_offset + row_bytes]);
        }

        renderer.update_ui_atlas(ctx, atlas_width, atlas_height, &atlas_pixels);

        let u0 = entry.uv[0];
        let v0 = entry.uv[1];
        let u3 = entry.uv[2];
        let v3 = entry.uv[3];
        let [s0, s1, s2, s3] = self.slice_image.u_splits;
        let [t0, t1, t2, t3] = self.slice_image.v_splits;
        let u_coords = [
            lerp(u0, u3, s0),
            lerp(u0, u3, s1),
            lerp(u0, u3, s2),
            lerp(u0, u3, s3),
        ];
        let v_coords = [
            lerp(v0, v3, t0),
            lerp(v0, v3, t1),
            lerp(v0, v3, t2),
            lerp(v0, v3, t3),
        ];

        let slice = FrameNineSlice::new(
            entry.page,
            u_coords,
            v_coords,
            self.slice_image.expand,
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
    let sdf_images = generate_ui_sdf_images()
        .into_iter()
        .map(|image| (image.name, image.image))
        .collect::<HashMap<_, _>>();
    let gradient_images = generate_ui_gradient_images()
        .into_iter()
        .map(|image| (image.name, image.image))
        .collect::<HashMap<_, _>>();

    let corner_base = sdf_images
        .get("ui_corner_64")
        .expect("missing ui_corner_64 asset");
    let corner_glow = sdf_images
        .get("ui_corner_glow_64")
        .expect("missing ui_corner_glow_64 asset");
    let corner_shadow = sdf_images
        .get("ui_corner_shadow_64")
        .expect("missing ui_corner_shadow_64 asset");

    let soft_line = gradient_images
        .get("ui_gradient_soft_line")
        .expect("missing ui_gradient_soft_line asset");
    let edge_glow = gradient_images
        .get("ui_gradient_edge_glow")
        .expect("missing ui_gradient_edge_glow asset");
    let edge_shadow = gradient_images
        .get("ui_gradient_edge_shadow")
        .expect("missing ui_gradient_edge_shadow asset");

    let visuals = Style::default().visuals.window;
    let corner_span = corner_base.width();
    let outer_margin = corner_glow
        .width()
        .max(corner_shadow.width())
        .saturating_sub(corner_span);
    let expand_extent = outer_margin + corner_span;
    let center_span = 160u32;

    let width = expand_extent * 2 + center_span;
    let height = expand_extent * 2 + center_span;
    let mut image = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));

    let fill = visuals
        .fill
        .unwrap_or_else(|| Color32::from_rgb(36, 44, 62));
    let fill_color = color32_to_rgba(fill);
    let fill_rgb = [fill_color[0], fill_color[1], fill_color[2]];
    let left = outer_margin;
    let right = width - outer_margin;
    let top = outer_margin;
    let bottom = height - outer_margin;

    fill_rect(
        &mut image,
        left + corner_span,
        top,
        right - corner_span,
        bottom,
        fill_color,
    );
    fill_rect(
        &mut image,
        left,
        top + corner_span,
        left + corner_span,
        bottom - corner_span,
        fill_color,
    );
    fill_rect(
        &mut image,
        right - corner_span,
        top + corner_span,
        right,
        bottom - corner_span,
        fill_color,
    );

    let gradients = EdgeGradients {
        soft: soft_line,
        glow: edge_glow,
        shadow: edge_shadow,
    };
    let edge_colors = EdgeColors {
        highlight: [206, 228, 255],
        glow: [82, 132, 232],
        shadow: [12, 16, 28],
    };

    let (stroke_width, stroke_color) = visuals
        .stroke
        .map(|stroke| {
            let width = stroke.width.max(1.0).round() as i32;
            let color = color32_to_rgba(stroke.color);
            (width, color)
        })
        .unwrap_or((0, Rgba([0, 0, 0, 0])));

    let inner_left = left + corner_span;
    let inner_right = right - corner_span;
    let inner_top = top + corner_span;
    let inner_bottom = bottom - corner_span;

    if stroke_width > 0 && stroke_color[3] > 0 {
        paint_horizontal_stroke(
            &mut image,
            inner_left..inner_right,
            inner_top as i32,
            stroke_width,
            stroke_color,
        );
        paint_horizontal_stroke(
            &mut image,
            inner_left..inner_right,
            inner_bottom as i32,
            stroke_width,
            stroke_color,
        );
        paint_vertical_stroke(
            &mut image,
            inner_top..inner_bottom,
            inner_left as i32,
            stroke_width,
            stroke_color,
        );
        paint_vertical_stroke(
            &mut image,
            inner_top..inner_bottom,
            inner_right as i32,
            stroke_width,
            stroke_color,
        );
    }

    const EDGE_STRIP_THICKNESS: i32 = 10;
    let top_center = inner_top as i32 - EDGE_STRIP_THICKNESS / 2;
    let bottom_center = inner_bottom as i32 + EDGE_STRIP_THICKNESS / 2;
    let left_center = inner_left as i32 - EDGE_STRIP_THICKNESS / 2;
    let right_center = inner_right as i32 + EDGE_STRIP_THICKNESS / 2;

    paint_horizontal_edge(
        &mut image,
        inner_left..inner_right,
        top_center,
        EDGE_STRIP_THICKNESS,
        &gradients,
        &edge_colors,
        false,
    );
    paint_horizontal_edge(
        &mut image,
        inner_left..inner_right,
        bottom_center,
        EDGE_STRIP_THICKNESS,
        &gradients,
        &edge_colors,
        true,
    );
    paint_vertical_edge(
        &mut image,
        inner_top..inner_bottom,
        left_center,
        EDGE_STRIP_THICKNESS,
        &gradients,
        &edge_colors,
        false,
    );
    paint_vertical_edge(
        &mut image,
        inner_top..inner_bottom,
        right_center,
        EDGE_STRIP_THICKNESS,
        &gradients,
        &edge_colors,
        true,
    );

    let shadow_color = [10, 15, 28];
    let glow_color = [82, 132, 240];

    let corner_positions = [
        CornerPlacement {
            dest: (
                left as i32 + corner_span as i32 - corner_shadow.width() as i32,
                top as i32 + corner_span as i32 - corner_shadow.height() as i32,
            ),
            flip_x: false,
            flip_y: false,
        },
        CornerPlacement {
            dest: (
                right as i32 - corner_span as i32,
                top as i32 + corner_span as i32 - corner_shadow.height() as i32,
            ),
            flip_x: true,
            flip_y: false,
        },
        CornerPlacement {
            dest: (
                left as i32 + corner_span as i32 - corner_shadow.width() as i32,
                bottom as i32 - corner_span as i32,
            ),
            flip_x: false,
            flip_y: true,
        },
        CornerPlacement {
            dest: (
                right as i32 - corner_span as i32,
                bottom as i32 - corner_span as i32,
            ),
            flip_x: true,
            flip_y: true,
        },
    ];

    for placement in &corner_positions {
        blit_corner(
            &mut image,
            corner_shadow,
            placement.dest,
            placement.flip_x,
            placement.flip_y,
            Some(shadow_color),
            0.85,
        );
        blit_corner(
            &mut image,
            corner_glow,
            (
                placement.dest.0 + (corner_shadow.width() as i32 - corner_glow.width() as i32),
                placement.dest.1 + (corner_shadow.height() as i32 - corner_glow.height() as i32),
            ),
            placement.flip_x,
            placement.flip_y,
            Some(glow_color),
            1.0,
        );
        blit_corner(
            &mut image,
            corner_base,
            (
                placement.dest.0 + (corner_shadow.width() as i32 - corner_base.width() as i32),
                placement.dest.1 + (corner_shadow.height() as i32 - corner_base.height() as i32),
            ),
            placement.flip_x,
            placement.flip_y,
            Some(fill_rgb),
            1.0,
        );
    }

    let u_splits = [
        0.0,
        inner_left as f32 / width as f32,
        inner_right as f32 / width as f32,
        1.0,
    ];
    let v_splits = [
        0.0,
        inner_top as f32 / height as f32,
        inner_bottom as f32 / height as f32,
        1.0,
    ];

    NineSliceImage {
        image,
        expand: Margin::same(expand_extent as f32),
        u_splits,
        v_splits,
    }
}

struct EdgeGradients<'a> {
    soft: &'a RgbaImage,
    glow: &'a RgbaImage,
    shadow: &'a RgbaImage,
}

struct EdgeColors {
    highlight: [u8; 3],
    glow: [u8; 3],
    shadow: [u8; 3],
}

struct CornerPlacement {
    dest: (i32, i32),
    flip_x: bool,
    flip_y: bool,
}

fn color32_to_rgba(color: Color32) -> Rgba<u8> {
    let [r, g, b, a] = color.to_rgba();
    Rgba([r, g, b, a])
}

fn fill_rect(image: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, color: Rgba<u8>) {
    for y in y0..y1 {
        for x in x0..x1 {
            *image.get_pixel_mut(x, y) = color;
        }
    }
}

fn blend_pixel(dst: &mut Rgba<u8>, src: Rgba<u8>) {
    let src_a = src[3] as f32 / 255.0;
    if src_a <= f32::EPSILON {
        return;
    }
    let dst_a = dst[3] as f32 / 255.0;
    let out_a = src_a + dst_a * (1.0 - src_a);
    let mut result = [0u8; 4];
    for i in 0..3 {
        let src_c = src[i] as f32 / 255.0;
        let dst_c = dst[i] as f32 / 255.0;
        let out_c = if out_a <= f32::EPSILON {
            0.0
        } else {
            (src_c * src_a + dst_c * dst_a * (1.0 - src_a)) / out_a
        };
        result[i] = (out_c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    }
    result[3] = (out_a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    *dst = Rgba(result);
}

fn rgba_with_alpha(rgb: [u8; 3], alpha: u8) -> Rgba<u8> {
    Rgba([rgb[0], rgb[1], rgb[2], alpha])
}

fn paint_horizontal_stroke(
    image: &mut RgbaImage,
    x_range: std::ops::Range<u32>,
    center_y: i32,
    width: i32,
    color: Rgba<u8>,
) {
    if width <= 0 || color[3] == 0 {
        return;
    }
    let offset = -(width / 2);
    for row in 0..width {
        let dest_y = center_y + offset + row;
        if dest_y < 0 || dest_y >= image.height() as i32 {
            continue;
        }
        for x in x_range.clone() {
            blend_pixel(image.get_pixel_mut(x, dest_y as u32), color);
        }
    }
}

fn paint_vertical_stroke(
    image: &mut RgbaImage,
    y_range: std::ops::Range<u32>,
    center_x: i32,
    width: i32,
    color: Rgba<u8>,
) {
    if width <= 0 || color[3] == 0 {
        return;
    }
    let offset = -(width / 2);
    for col in 0..width {
        let dest_x = center_x + offset + col;
        if dest_x < 0 || dest_x >= image.width() as i32 {
            continue;
        }
        for y in y_range.clone() {
            blend_pixel(image.get_pixel_mut(dest_x as u32, y), color);
        }
    }
}

fn paint_horizontal_edge(
    image: &mut RgbaImage,
    x_range: std::ops::Range<u32>,
    center_y: i32,
    thickness: i32,
    gradients: &EdgeGradients,
    colors: &EdgeColors,
    flip: bool,
) {
    let gradient_height = gradients.soft.height() as i32;
    let steps = thickness.clamp(1, gradient_height);
    let start_y = center_y - steps / 2;
    for row in 0..steps {
        let dest_y = start_y + row;
        if dest_y < 0 || dest_y >= image.height() as i32 {
            continue;
        }
        let src_row = sample_gradient_row(row, steps, gradients.soft.height(), flip);
        let highlight = gradients
            .soft
            .get_pixel(gradients.soft.width() / 2, src_row)[3];
        let glow = gradients
            .glow
            .get_pixel(gradients.glow.width() / 2, src_row)[3];
        let shadow = gradients
            .shadow
            .get_pixel(gradients.shadow.width() / 2, src_row)[3];
        let highlight_px = rgba_with_alpha(colors.highlight, highlight);
        let glow_px = rgba_with_alpha(colors.glow, glow);
        let shadow_px = rgba_with_alpha(colors.shadow, shadow);
        for x in x_range.clone() {
            let pixel = image.get_pixel_mut(x, dest_y as u32);
            blend_pixel(pixel, shadow_px);
            blend_pixel(pixel, glow_px);
            blend_pixel(pixel, highlight_px);
        }
    }
}

fn paint_vertical_edge(
    image: &mut RgbaImage,
    y_range: std::ops::Range<u32>,
    center_x: i32,
    thickness: i32,
    gradients: &EdgeGradients,
    colors: &EdgeColors,
    flip: bool,
) {
    let gradient_width = gradients.soft.height() as i32;
    let steps = thickness.clamp(1, gradient_width);
    let start_x = center_x - steps / 2;
    for col in 0..steps {
        let dest_x = start_x + col;
        if dest_x < 0 || dest_x >= image.width() as i32 {
            continue;
        }
        let src_row = sample_gradient_row(col, steps, gradients.soft.height(), flip);
        let highlight = gradients
            .soft
            .get_pixel(gradients.soft.width() / 2, src_row)[3];
        let glow = gradients
            .glow
            .get_pixel(gradients.glow.width() / 2, src_row)[3];
        let shadow = gradients
            .shadow
            .get_pixel(gradients.shadow.width() / 2, src_row)[3];
        let highlight_px = rgba_with_alpha(colors.highlight, highlight);
        let glow_px = rgba_with_alpha(colors.glow, glow);
        let shadow_px = rgba_with_alpha(colors.shadow, shadow);
        for y in y_range.clone() {
            let pixel = image.get_pixel_mut(dest_x as u32, y);
            blend_pixel(pixel, shadow_px);
            blend_pixel(pixel, glow_px);
            blend_pixel(pixel, highlight_px);
        }
    }
}

fn sample_gradient_row(index: i32, steps: i32, height: u32, flip: bool) -> u32 {
    if height == 0 {
        return 0;
    }
    if steps <= 1 {
        return if flip { height - 1 } else { 0 };
    }
    let max_index = height - 1;
    let t = index as f32 / (steps - 1) as f32;
    let position = if flip { 1.0 - t } else { t };
    let sample = position * max_index as f32;
    sample.round().clamp(0.0, max_index as f32) as u32
}

fn blit_corner(
    target: &mut RgbaImage,
    source: &RgbaImage,
    dest: (i32, i32),
    flip_x: bool,
    flip_y: bool,
    tint: Option<[u8; 3]>,
    alpha_scale: f32,
) {
    for y in 0..source.height() {
        for x in 0..source.width() {
            let sx = if flip_x { source.width() - 1 - x } else { x };
            let sy = if flip_y { source.height() - 1 - y } else { y };
            let mut sample = *source.get_pixel(sx, sy);
            let alpha = (sample[3] as f32 * alpha_scale).clamp(0.0, 255.0) as u8;
            if alpha == 0 {
                continue;
            }
            let color = if let Some(rgb) = tint {
                rgba_with_alpha(rgb, alpha)
            } else {
                sample[3] = alpha;
                sample
            };
            let dx = dest.0 + x as i32;
            let dy = dest.1 + y as i32;
            if dx < 0 || dy < 0 || dx >= target.width() as i32 || dy >= target.height() as i32 {
                continue;
            }
            blend_pixel(target.get_pixel_mut(dx as u32, dy as u32), color);
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
