use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use log::{error, info};

use crate::runtime::DemoUi;
use eui::{
    Button, ButtonEvent, Label, Panel, ProgressBar, RetainerPanel, RetainerUpdateMode,
    SegmentedControl, SegmentedEvent, Slider, Text, TextStyle, UiFrame, UiRuntime, Widget,
    WidgetId,
};
use input::UiInputFrame;
use math::{Color32, UiMesh, Vec2};
use render::{RenderContext, UiMeshRenderer};
use wgpu::{
    BufferDescriptor, COPY_BYTES_PER_ROW_ALIGNMENT, Color, CompositeAlphaMode, DeviceDescriptor,
    Extent3d, MapMode, PollType, PresentMode, TexelCopyBufferInfo, TexelCopyBufferLayout,
    TexelCopyTextureInfo, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor,
};

/// 演示 RetainerPanel 缓存与离屏导出的测试界面。
pub struct RetainerUi {
    runtime: UiRuntime,
    capture: Option<RetainerCapture>,
    retainer_panel_id: WidgetId,
    retainer_version_label_id: WidgetId,
    retainer_value_label_id: WidgetId,
    retainer_progress_id: WidgetId,
    retainer_refresh_button_id: WidgetId,
    content_slider_id: WidgetId,
    content_value_label_id: WidgetId,
    invalidate_button_id: WidgetId,
    update_mode_segmented_id: WidgetId,
    update_mode_label_id: WidgetId,
    interval_slider_id: WidgetId,
    interval_label_id: WidgetId,
    capture_button_id: WidgetId,
    status_label_id: WidgetId,
    cache_status_label_id: WidgetId,
    selected_mode: RetainerUpdateMode,
    content_value: f32,
    interval_frames: u32,
    retainer_version: u32,
    last_size: Option<Vec2>,
}

impl RetainerUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(18.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 32.0;
        title_style.color = Color32::from_rgb(230, 236, 255);
        root.push(Text::new("RetainerPanel 缓存测试", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(194, 202, 220);
        root.push(Text::new(
            "该示例演示 RetainerPanel 的离屏缓存。拖动滑杆或点击内部按钮可修改缓存内容，\
            并使用下方的导出按钮将缓存写入 PNG 文件。",
            info_style,
        ));

        let mut retainer_content = Panel::new();
        retainer_content.set_padding(20.0);
        retainer_content.set_spacing(12.0);
        {
            let style = retainer_content.style_mut();
            style.background = Some(Color32::from_rgb(40, 46, 64));
            style.border_color = Some(Color32::from_rgba_unmultiplied(90, 130, 200, 180));
            style.border_width = 1.0;
            style.shadow = None;
        }

        let mut header_style = TextStyle::default();
        header_style.font_size = 20.0;
        header_style.color = Color32::from_rgb(214, 220, 240);
        retainer_content.push(Text::new("缓存内容预览", header_style));

        let retainer_version_label_id = retainer_content.push(Label::new("缓存内容版本：#1"));
        let retainer_value_label_id = retainer_content.push(Label::new("内容填充值：0%"));

        let mut progress_bar = ProgressBar::new(0.0, 1.0);
        let mut progress_style = *progress_bar.style();
        progress_style.background = Color32::from_rgb(48, 54, 72);
        progress_style.fill_color = Color32::from_rgb(110, 168, 255);
        progress_style.text_color = Color32::from_rgb(240, 244, 255);
        progress_bar.style_mut().clone_from(&progress_style);
        let retainer_progress_id = retainer_content.push(progress_bar);

        let retainer_refresh_button_id = retainer_content.push(Button::new("更新缓存内容"));

        retainer_content.push(Label::new(
            "RetainerPanel 仅在缓存失效时重新渲染。观察右侧标签可验证缓存状态。",
        ));

        let mut retainer_panel = RetainerPanel::new(Box::new(retainer_content));
        let retainer_panel_id = retainer_panel.id();
        retainer_panel.set_clip_content(true);

        root.add_child(Box::new(retainer_panel));

        let content_value_label_id = root.push(Label::new("内容滑杆：0%"));
        let mut content_slider = Slider::new(0.0, 100.0);
        content_slider.set_value(40.0);
        content_slider.set_step(Some(1.0));
        let content_slider_id = root.push(content_slider);

        let invalidate_button_id = root.push(Button::new("手动请求 Retainer 重绘"));

        root.push(Label::new("刷新策略"));
        let update_mode_label_id = root.push(Label::new("刷新模式：按需刷新"));
        let update_mode_segmented_id =
            root.push(SegmentedControl::new(["按需刷新", "每帧刷新", "定期间隔"]));

        let interval_label_id = root.push(Label::new("定期刷新间隔：60 帧"));
        let mut interval_slider = Slider::new(1.0, 240.0);
        interval_slider.set_step(Some(1.0));
        interval_slider.set_value(60.0);
        let interval_slider_id = root.push(interval_slider);

        let cache_status_label_id = root.push(Label::new("缓存状态：尚未绘制"));

        let capture_button_id = root.push(Button::new("导出缓存为 PNG"));
        let status_label_id = root.push(Label::new("状态：等待操作"));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        let mut ui = Self {
            runtime,
            capture: None,
            retainer_panel_id,
            retainer_version_label_id,
            retainer_value_label_id,
            retainer_progress_id,
            retainer_refresh_button_id,
            content_slider_id,
            content_value_label_id,
            invalidate_button_id,
            update_mode_segmented_id,
            update_mode_label_id,
            interval_slider_id,
            interval_label_id,
            capture_button_id,
            status_label_id,
            cache_status_label_id,
            selected_mode: RetainerUpdateMode::WhenDirty,
            content_value: 40.0,
            interval_frames: 60,
            retainer_version: 1,
            last_size: None,
        };

        let _ = ui.update_content_value_label();
        let _ = ui.update_interval_label();
        let _ = ui.update_update_mode_label();
        let _ = ui.update_retainer_value_label();
        let _ = ui.update_retainer_version_label();

        ui
    }

    fn handle_frame(&mut self, frame: UiFrame, size: Vec2) -> math::UiMesh {
        let mut ui_changed = false;
        self.last_size = Some(size);

        for (id, event) in &frame.button_events {
            if *id == self.capture_button_id && matches!(event, ButtonEvent::Clicked) {
                match self.capture_retainer_to_png(size) {
                    Ok(path) => {
                        info!("retainer cache saved to {:?}", path);
                        ui_changed |=
                            self.update_status_label(&format!("状态：已保存到 {}", path.display()));
                    }
                    Err(err) => {
                        error!("failed to export retainer cache: {err:?}");
                        ui_changed |= self.update_status_label(&format!("状态：导出失败 - {err}"));
                    }
                }
            } else if *id == self.invalidate_button_id && matches!(event, ButtonEvent::Clicked) {
                if let Some(retainer) = self.retainer_panel_mut() {
                    retainer.invalidate();
                    ui_changed = true;
                }
                ui_changed |= self.update_status_label("状态：已请求手动重绘");
            } else if *id == self.retainer_refresh_button_id
                && matches!(event, ButtonEvent::Clicked)
            {
                self.retainer_version = self.retainer_version.saturating_add(1);
                ui_changed |= self.update_retainer_version_label();
                if let Some(retainer) = self.retainer_panel_mut() {
                    retainer.invalidate();
                    ui_changed = true;
                }
            }
        }

        for (id, event) in &frame.slider_events {
            if *id == self.content_slider_id && event.changed {
                self.content_value = event.value;
                ui_changed |= self.update_content_value_label();
                ui_changed |= self.update_retainer_value_label();
                ui_changed |= self.apply_content_value();
                if let Some(retainer) = self.retainer_panel_mut() {
                    retainer.invalidate();
                    ui_changed = true;
                }
            } else if *id == self.interval_slider_id && event.changed {
                self.interval_frames = event.value.round().clamp(1.0, 240.0) as u32;
                ui_changed |= self.update_interval_label();
                if matches!(self.selected_mode, RetainerUpdateMode::Interval(_)) {
                    ui_changed |= self.apply_update_mode();
                }
            }
        }

        for (id, event) in &frame.segmented_events {
            if *id == self.update_mode_segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    let new_mode = match *index {
                        0 => RetainerUpdateMode::WhenDirty,
                        1 => RetainerUpdateMode::Always,
                        _ => RetainerUpdateMode::Interval(self.interval_frames.max(1)),
                    };
                    if self.selected_mode != new_mode {
                        self.selected_mode = new_mode;
                        ui_changed |= self.apply_update_mode();
                        ui_changed |= self.update_update_mode_label();
                    }
                }
            }
        }

        ui_changed |= self.refresh_cache_info_label();

        if ui_changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn retainer_panel_mut(&mut self) -> Option<&mut RetainerPanel> {
        self.runtime
            .scene_mut()
            .widget_mut(self.retainer_panel_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<RetainerPanel>())
    }

    fn update_status_label(&mut self, text: &str) -> bool {
        self.set_label_text(self.status_label_id, text)
    }

    fn update_content_value_label(&mut self) -> bool {
        let text = format!("内容滑杆：{:.0}%", self.content_value);
        self.set_label_text(self.content_value_label_id, &text)
    }

    fn update_retainer_value_label(&mut self) -> bool {
        let text = format!("内容填充值：{:.0}%", self.content_value);
        self.set_label_text(self.retainer_value_label_id, &text)
    }

    fn update_retainer_version_label(&mut self) -> bool {
        let text = format!("缓存内容版本：#{}", self.retainer_version);
        self.set_label_text(self.retainer_version_label_id, &text)
    }

    fn update_update_mode_label(&mut self) -> bool {
        let text = match self.selected_mode {
            RetainerUpdateMode::Always => "刷新模式：每帧刷新".to_string(),
            RetainerUpdateMode::WhenDirty => "刷新模式：按需刷新".to_string(),
            RetainerUpdateMode::Interval(frames) => {
                format!("刷新模式：每 {frames} 帧更新")
            }
        };
        self.set_label_text(self.update_mode_label_id, &text)
    }

    fn update_interval_label(&mut self) -> bool {
        let text = format!("定期刷新间隔：{} 帧", self.interval_frames);
        self.set_label_text(self.interval_label_id, &text)
    }

    fn apply_update_mode(&mut self) -> bool {
        let desired = match self.selected_mode {
            RetainerUpdateMode::Interval(_) => {
                RetainerUpdateMode::Interval(self.interval_frames.max(1))
            }
            mode => mode,
        };
        self.selected_mode = desired;
        if let Some(retainer) = self.retainer_panel_mut() {
            let current = retainer.update_mode();
            retainer.set_update_mode(desired);
            current != desired
        } else {
            false
        }
    }

    fn apply_content_value(&mut self) -> bool {
        let value = (self.content_value / 100.0).clamp(0.0, 1.0);
        let progress_changed = {
            if let Some(widget) = self
                .runtime
                .scene_mut()
                .widget_mut(self.retainer_progress_id)
            {
                if let Some(bar) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                    let before = bar.value();
                    bar.set_value(value);
                    (bar.value() - before).abs() > f32::EPSILON
                } else {
                    false
                }
            } else {
                false
            }
        };
        progress_changed
    }

    fn refresh_cache_info_label(&mut self) -> bool {
        let info = {
            let scene = self.runtime.scene();
            if let Some(retainer) = scene
                .widget(self.retainer_panel_id)
                .and_then(|widget| widget.as_any().downcast_ref::<RetainerPanel>())
            {
                if let Some(snapshot) = retainer.cache_snapshot() {
                    format!(
                        "缓存几何：顶点 {} / 索引 {} / 字形 {}，距上次重绘 {} 帧",
                        snapshot.mesh.vertices.len(),
                        snapshot.mesh.indices.len(),
                        snapshot.mesh.glyphs.len(),
                        snapshot.frames_since_redraw,
                    )
                } else {
                    "缓存状态：等待首次渲染".to_string()
                }
            } else {
                "缓存状态：未找到 RetainerPanel".to_string()
            }
        };
        self.set_label_text(self.cache_status_label_id, &info)
    }

    fn set_label_text(&mut self, id: WidgetId, text: &str) -> bool {
        if let Some(widget) = self.runtime.scene_mut().widget_mut(id) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                if label.text() != text {
                    label.set_text(text);
                    return true;
                }
            }
        }
        false
    }

    fn capture_retainer_to_png(&mut self, size: Vec2) -> Result<PathBuf> {
        let mut snapshot = None;
        let mut bounds = None;
        {
            let scene = self.runtime.scene();
            if let Some(retainer) = scene
                .widget(self.retainer_panel_id)
                .and_then(|widget| widget.as_any().downcast_ref::<RetainerPanel>())
            {
                bounds = Some(retainer.bounds());
                snapshot = retainer.cache_snapshot();
            }
        }

        if snapshot.is_none() {
            self.runtime.render(size);
            let scene = self.runtime.scene();
            if let Some(retainer) = scene
                .widget(self.retainer_panel_id)
                .and_then(|widget| widget.as_any().downcast_ref::<RetainerPanel>())
            {
                bounds = Some(retainer.bounds());
                snapshot = retainer.cache_snapshot();
            }
        }

        let bounds = bounds.ok_or_else(|| anyhow!("无法获取 RetainerPanel 布局信息"))?;
        let snapshot = snapshot.ok_or_else(|| anyhow!("RetainerPanel 缓存尚未生成"))?;

        let width = bounds.width().ceil().max(1.0) as u32;
        let height = bounds.height().ceil().max(1.0) as u32;
        let origin = bounds.min;
        let rebased_mesh = rebase_mesh(&snapshot.mesh, origin);

        let atlas = self.runtime.font_atlas();
        let capture = self.capture_renderer()?;

        let output_dir = std::env::current_dir()
            .context("无法获取当前工作目录")?
            .join("captures")
            .join("retainer_panel");
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::from_secs(0))
            .as_millis();
        let path = output_dir.join(format!("retainer_capture_{timestamp}.png"));

        capture.save_png(&rebased_mesh, &atlas, width, height, &path)?;
        Ok(path)
    }

    fn capture_renderer(&mut self) -> Result<&mut RetainerCapture> {
        if self.capture.is_none() {
            self.capture = Some(RetainerCapture::new()?);
        }
        Ok(self.capture.as_mut().expect("capture renderer initialized"))
    }
}

impl DemoUi for RetainerUi {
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
        self.last_size = Some(size);
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> math::UiMesh {
        self.handle_frame(frame, size)
    }
}

struct RetainerCapture {
    context: RenderContext<'static>,
    renderer: UiMeshRenderer,
    format: TextureFormat,
}

impl RetainerCapture {
    fn new() -> Result<Self> {
        let instance = Arc::new(wgpu::Instance::new(&wgpu::InstanceDescriptor::default()));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .map_err(|_| anyhow!("未找到可用的图形适配器"))?;

        let adapter_features = adapter.features();
        let mut required_features = wgpu::Features::empty();
        if adapter_features.contains(wgpu::Features::POLYGON_MODE_LINE) {
            required_features |= wgpu::Features::POLYGON_MODE_LINE;
        }

        let required_limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());

        let mut descriptor = DeviceDescriptor::default();
        descriptor.label = Some("retainer.capture.device");
        descriptor.required_features = required_features;
        descriptor.required_limits = required_limits;

        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))
            .map_err(|err| anyhow!("创建离屏设备失败: {err}"))?;

        let device = Arc::new(device);
        let queue = Arc::new(queue);
        let format = TextureFormat::Rgba8UnormSrgb;

        let config = wgpu::SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT,
            format,
            width: 1,
            height: 1,
            present_mode: PresentMode::Immediate,
            alpha_mode: CompositeAlphaMode::Opaque,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };

        let context = RenderContext::new(instance, device, queue, None, Some(config.clone()));
        let mut renderer = UiMeshRenderer::new(&context);
        renderer.update_viewport(&context, config.width, config.height);

        Ok(Self {
            context,
            renderer,
            format,
        })
    }

    fn save_png(
        &mut self,
        mesh: &UiMesh,
        atlas: &eui::SharedFontAtlas,
        width: u32,
        height: u32,
        path: &Path,
    ) -> Result<()> {
        self.ensure_viewport(width, height);
        self.renderer.update_font_atlas(&self.context, atlas);
        self.renderer.upload_mesh(&self.context, mesh);

        let texture = self.context.device().create_texture(&TextureDescriptor {
            label: Some("retainer.capture.texture"),
            size: Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: self.format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor::default());

        self.renderer
            .render_to_view(&self.context, &view, Color::TRANSPARENT);

        let row_bytes = width * 4;
        let aligned_row = align_to(row_bytes, COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer_size = aligned_row as u64 * height as u64;

        let buffer = self.context.device().create_buffer(&BufferDescriptor {
            label: Some("retainer.capture.readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut encoder =
            self.context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("retainer.capture.encoder"),
                });

        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(aligned_row),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        self.context.queue().submit([encoder.finish()]);

        let buffer_slice = buffer.slice(..);
        let (sender, receiver) = mpsc::channel();
        buffer_slice.map_async(MapMode::Read, move |res| {
            let _ = sender.send(res);
        });
        self.context
            .device()
            .poll(PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .ok();

        receiver
            .recv()
            .context("读取缓存图像失败")?
            .context("GPU 读取缓存映射失败")?;

        let data = buffer_slice.get_mapped_range();
        let mut pixels = vec![0u8; (row_bytes * height) as usize];
        for row in 0..height as usize {
            let src_offset = row * aligned_row as usize;
            let dst_offset = row * row_bytes as usize;
            pixels[dst_offset..dst_offset + row_bytes as usize]
                .copy_from_slice(&data[src_offset..src_offset + row_bytes as usize]);
        }
        drop(data);
        buffer.unmap();

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("无法创建输出目录: {}", parent.display()))?;
        }
        let file =
            File::create(path).with_context(|| format!("无法创建 PNG 文件: {}", path.display()))?;
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().context("写入 PNG 头部失败")?;
        writer
            .write_image_data(&pixels)
            .context("写入 PNG 像素失败")?;
        writer.finish().context("完成 PNG 写入失败")?;

        Ok(())
    }

    fn ensure_viewport(&mut self, width: u32, height: u32) {
        let mut config =
            self.context
                .surface_config()
                .cloned()
                .unwrap_or(wgpu::SurfaceConfiguration {
                    usage: TextureUsages::RENDER_ATTACHMENT,
                    format: self.format,
                    width: 1,
                    height: 1,
                    present_mode: PresentMode::Immediate,
                    alpha_mode: CompositeAlphaMode::Opaque,
                    view_formats: vec![],
                    desired_maximum_frame_latency: 1,
                });
        let desired_width = width.max(1);
        let desired_height = height.max(1);
        if config.width != desired_width || config.height != desired_height {
            config.width = desired_width;
            config.height = desired_height;
            self.context.configure_surface(config.clone());
            self.renderer
                .update_viewport(&self.context, config.width, config.height);
        }
    }
}

fn rebase_mesh(mesh: &UiMesh, origin: Vec2) -> UiMesh {
    let mut rebased = mesh.clone();
    for vertex in &mut rebased.vertices {
        vertex.pos -= origin;
        vertex.clip_min -= origin;
        vertex.clip_max -= origin;
    }
    for glyph in &mut rebased.glyphs {
        glyph.min -= origin;
        glyph.max -= origin;
        glyph.clip_min -= origin;
        glyph.clip_max -= origin;
    }
    rebased
}

fn align_to(value: u32, alignment: u32) -> u32 {
    if alignment == 0 {
        return value;
    }
    ((value + alignment - 1) / alignment) * alignment
}
