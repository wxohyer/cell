//! EUI 宿主版外壳：参数面板/画廊/状态栏全部用 cell EUI 类库
//! （声明式 XML/CSS + token 样式），特效舞台作为外部图像生产者
//! 编码进宿主同一 encoder（encode_gpu_frame），与 EUI 同帧合成。
//! 宿主持 surface/窗口/输入，应用不自建 wgpu surface ——
//! 一期自建 surface 时 Instance 局部变量提前 drop 导致 macOS
//! SurfaceId 不存在崩溃，此路径已整体消除。

use std::{collections::BTreeMap, sync::Arc, time::Instant};

use eui::{
    Button, ButtonKind, DeclarativeUi, FontAtlas, Slider, ThemeDefinition, UiAction, UiActionKind,
    UiActionValue, UiFrame, UiInputFrame, UiRuntime, UiValue, Visibility, WidgetFactoryRegistry,
    WidgetId, WidgetVisibility,
};
use eui_components::ImageViewport;
use eui_winit::{EuiApplication, FrameOutput, FramePolicy, UiGpuFrame, WindowSpec};
use input::{InputConfig, InputFrame, UiInputEventKind, UiInputKey};
use math::Vec2;

use crate::{
    render::Renderer,
    sim::{Effect, MAX_PARAMS, State},
};

pub fn run() -> anyhow::Result<()> {
    eui_winit::run_app::<Lab>(
        WindowSpec::new("UI 特效实验室", (1440, 900)).with_min_size(1080, 680),
    )
}

struct PendingImage {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    name: String,
}

pub struct Lab {
    ui: DeclarativeUi,
    state: State,
    renderer: Option<(Arc<wgpu::Device>, Renderer)>,
    pending_image: Option<PendingImage>,
    image_name: Option<String>,
    notice: String,
    clipboard_pending: Option<String>,
    last: Instant,
    stage_size: Vec2,
    pointer_on_stage: bool,
    dirty: bool,
}

impl Lab {
    fn id(&self, key: &str) -> WidgetId {
        self.ui.output().id(key).expect("lab control")
    }

    fn viewport_rect(&self) -> Option<(Vec2, Vec2)> {
        self.runtime()
            .scene()
            .with_widget(self.id("viewport"), |w| {
                let b = w.bounds();
                (b.min, b.size())
            })
    }

    fn switch(&mut self, effect: Effect) {
        self.state.switch(effect);
        self.dirty = true;
    }

    fn sync(&mut self) {
        let s = &self.state;
        let defs = s.effect.params();
        let model = self.ui.view_model_mut();
        model.insert("effectName".into(), UiValue::Text(s.effect.name().into()));
        model.insert("hint".into(), UiValue::Text(s.effect.hint().into()));
        model.insert("notice".into(), UiValue::Text(self.notice.clone()));
        model.insert(
            "imageName".into(),
            UiValue::Text(match &self.image_name {
                Some(name) => format!("卡面图片：{name}"),
                None => "卡面：程序化（拖放图片可替换）".into(),
            }),
        );
        for i in 0..MAX_PARAMS {
            let (name, text, note) = match defs.get(i) {
                Some(def) => (
                    def.label.to_string(),
                    format!("{:.*}{}", def.decimals, s.params[i], def.unit),
                    def.note.to_string(),
                ),
                None => (String::new(), String::new(), String::new()),
            };
            model.insert(format!("p{i}Name"), UiValue::Text(name));
            model.insert(format!("p{i}Text"), UiValue::Text(text));
            model.insert(format!("p{i}Note"), UiValue::Text(note));
        }
        model.insert(
            "progressText".into(),
            UiValue::Text(format!("{:.0}%", s.progress * 100.0)),
        );
        self.ui.apply_bindings();

        // 滑杆真实范围/值、行可见性、特效按钮选中态、卡面按钮文案（命令式同步）
        let row_ids: Vec<_> = (0..MAX_PARAMS)
            .map(|i| self.id(&format!("row{i}")))
            .collect();
        let slider_ids: Vec<_> = (0..MAX_PARAMS).map(|i| self.id(&format!("p{i}"))).collect();
        let fx_ids: Vec<_> = (0..Effect::ALL.len())
            .map(|i| self.id(&format!("fx{i}")))
            .collect();
        let progress_row_id = self.id("progress-row");
        let progress_slider_id = self.id("progress");
        let art_btn_id = self.id("art");
        let scene = self.ui.runtime_mut().scene_mut();
        for i in 0..MAX_PARAMS {
            let row = row_ids[i];
            let visible = defs.get(i).is_some();
            scene.with_widget_mut_as::<Visibility, _>(row, |w| {
                w.set_visibility(if visible {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                });
            });
            if let Some(def) = defs.get(i) {
                let slider = slider_ids[i];
                let value = s.params[i];
                scene.with_widget_mut_as::<Slider, _>(slider, |sl| {
                    sl.set_bounds(def.min, def.max);
                    sl.set_value(value);
                });
            }
        }
        let progress_row = progress_row_id;
        let show_progress = s.effect.is_progress();
        scene.with_widget_mut_as::<Visibility, _>(progress_row, |w| {
            w.set_visibility(if show_progress {
                WidgetVisibility::Visible
            } else {
                WidgetVisibility::Collapsed
            });
        });
        let progress_id = progress_slider_id;
        let progress = s.progress;
        scene.with_widget_mut_as::<Slider, _>(progress_id, |sl| {
            sl.set_bounds(0.0, 1.0);
            sl.set_value(progress);
        });
        for (i, effect) in Effect::ALL.iter().enumerate() {
            let btn = fx_ids[i];
            let selected = *effect == s.effect;
            scene.with_widget_mut_as::<Button, _>(btn, |b| {
                b.set_kind(if selected {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Secondary
                });
            });
        }
        let art_btn = art_btn_id;
        let art_label = if s.art > 1.5 {
            "卡面：图片"
        } else if s.art > 0.5 {
            "卡面：UI 卡片"
        } else {
            "卡面：日落"
        };
        scene.with_widget_mut_as::<Button, _>(art_btn, |b| b.set_label(art_label));
        self.dirty = false;
    }

    fn action(&mut self, action: &UiAction) {
        // 滑杆（参数/进度）
        if let UiActionValue::Number(v) = action.value {
            for i in 0..MAX_PARAMS {
                if action.source == self.id(&format!("p{i}")) {
                    self.state.set_param(i, v as f32);
                    self.dirty = true;
                    return;
                }
            }
            if action.source == self.id("progress") {
                self.state.scrub_to(v as f32);
                self.dirty = true;
                return;
            }
        }
        if action.kind != UiActionKind::Activated {
            return;
        }
        match self.ui.command_for(action.source) {
            Some(cmd) if cmd.starts_with("effect:") => {
                if let Ok(i) = cmd[7..].parse::<usize>() {
                    self.switch(Effect::from_index(i));
                }
            }
            Some("trigger") => self.state.trigger(),
            Some("reset") => self.state.reset(),
            Some("theme") => {
                self.state.dark = !self.state.dark;
                let theme = if self.state.dark {
                    ThemeDefinition::dark()
                } else {
                    ThemeDefinition::light()
                }
                .resolve()
                .expect("theme");
                let _ = self.ui.set_theme(theme);
                self.dirty = true;
            }
            Some("art") => {
                self.state.art = if self.state.art > 1.5 {
                    0.0
                } else if self.state.art > 0.5 {
                    if self.image_name.is_some() { 2.0 } else { 0.0 }
                } else {
                    1.0
                };
                self.dirty = true;
            }
            Some("copy") => {
                self.clipboard_pending = Some(self.state.params_json());
                self.notice = "参数 JSON 已复制".into();
                self.dirty = true;
            }
            _ => {}
        }
    }

    fn load_dropped(&mut self, path: &std::path::Path) {
        match image::open(path) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (width, height) = rgba.dimensions();
                self.state.image_aspect = width as f32 / height.max(1) as f32;
                self.state.art = 2.0;
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "image".into());
                self.notice = format!("已替换卡面：{name}（{width}×{height}）");
                self.image_name = Some(name.clone());
                self.pending_image = Some(PendingImage {
                    rgba: rgba.into_raw(),
                    width,
                    height,
                    name,
                });
            }
            Err(e) => {
                self.notice = format!("图片读取失败：{e}");
            }
        }
        self.dirty = true;
    }
}

impl EuiApplication for Lab {
    fn init() -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).expect("factories");
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("Cell icons"))
            .expect("icons");
        let resources = eui::DeclarativeUiResources::new(
            FontAtlas::default_shared(),
            eui::image::UiTextureAtlas::default_shared(),
        )
        .with_icons(eui::IconResourceContext::shared(icons));
        let ui = DeclarativeUi::with_shared_resources_and_theme(
            include_str!("../ui/lab.eui.xml"),
            include_str!("../ui/lab.eui.css"),
            &factories,
            BTreeMap::new(),
            ThemeDefinition::light().resolve().expect("theme"),
            resources,
        )
        .expect("lab layout");
        let mut lab = Self {
            ui,
            state: State::new(900.0, 720.0),
            renderer: None,
            pending_image: None,
            image_name: None,
            notice: String::new(),
            clipboard_pending: None,
            last: Instant::now(),
            stage_size: Vec2::new(900.0, 720.0),
            pointer_on_stage: false,
            dirty: true,
        };
        lab.sync();
        lab
    }

    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }

    fn input_config() -> InputConfig {
        InputConfig::from_ron_str(
            r#"(
                schema_id: "cell.input_config",
                schema_version: 1,
                contexts: [],
            )"#,
        )
        .expect("input config")
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        if let Some((path, _)) = input.dropped_file() {
            let path = path.to_path_buf();
            self.load_dropped(&path);
        }
        let ui_input = input.ui();
        // 键盘快捷键（与一期一致）
        for ev in ui_input.events() {
            if let UiInputEventKind::Key {
                key, pressed: true, ..
            } = &ev.kind
            {
                match key {
                    UiInputKey::Character(c) => match c.as_str() {
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "0" => {
                            // 1-9 对应前九项，0 对应第 10 项
                            let i = (c.parse::<usize>().unwrap() + 9) % 10;
                            self.switch(Effect::from_index(i));
                        }
                        "r" | "R" => self.state.reset(),
                        "t" | "T" => {
                            self.state.dark = !self.state.dark;
                            let theme = if self.state.dark {
                                ThemeDefinition::dark()
                            } else {
                                ThemeDefinition::light()
                            }
                            .resolve()
                            .expect("theme");
                            let _ = self.ui.set_theme(theme);
                            self.dirty = true;
                        }
                        "c" | "C" => {
                            self.state.art = if self.state.art > 0.5 { 0.0 } else { 1.0 };
                            self.dirty = true;
                        }
                        "," => self.state.scrub(-0.03),
                        "." => self.state.scrub(0.03),
                        _ => {}
                    },
                    UiInputKey::Space => self.state.trigger(),
                    _ => {}
                }
            }
        }
        // 舞台指针：全局指针 + viewport 矩形仲裁（ImageViewport 只给
        // Orbit/Pan delta 与 Activate，绝对拖拽流需自理，见 EUI_REQUIREMENTS）
        if let (Some(pos), Some((min, size))) = (ui_input.pointer_position(), self.viewport_rect())
        {
            let local = [pos.x - min.x, pos.y - min.y];
            let inside =
                local[0] >= 0.0 && local[1] >= 0.0 && local[0] <= size.x && local[1] <= size.y;
            if ui_input.pointer_pressed() && inside {
                self.pointer_on_stage = true;
                self.state.pointer_down(local);
            } else if self.pointer_on_stage {
                if ui_input.pointer_down() {
                    self.state.pointer_move(local);
                }
                if ui_input.pointer_released() {
                    self.state.pointer_up(local);
                    self.pointer_on_stage = false;
                }
            }
        } else if ui_input.pointer_released() {
            self.pointer_on_stage = false;
        }
    }

    fn take_clipboard_text(&mut self) -> Option<String> {
        self.clipboard_pending.take()
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        self.state.update(dt);
        if let Some((_, stage)) = self.viewport_rect() {
            if (stage - self.stage_size).length() > 0.5 {
                self.stage_size = stage;
                self.state.layout(stage.x, stage.y);
            }
        }
        if self.dirty || self.state.effect.is_progress() {
            self.sync();
        }
        self.runtime_mut().update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let actions = frame.actions.clone();
        for action in &actions {
            self.action(action);
        }
        if self.dirty {
            self.sync();
            FrameOutput::new(self.runtime_mut().render(size), true)
        } else {
            FrameOutput::new(frame.mesh, frame.mesh_changed)
        }
    }

    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        let Some((min, size)) = self.viewport_rect() else {
            return;
        };
        let _ = min;
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let image = self
            .runtime()
            .scene()
            .with_widget(self.id("viewport"), |w| {
                w.as_any()
                    .downcast_ref::<ImageViewport>()
                    .map(|v| v.image_id())
            })
            .flatten();
        let Some(image) = image else { return };
        let scale = frame.scale_factor.min(1920.0 / size.x).min(1440.0 / size.y);
        let px = (
            (size.x * scale).ceil() as u32,
            (size.y * scale).ceil() as u32,
        );
        let target = match frame.images.get(image) {
            Some(t) if t.size() == px => t.clone(),
            _ => match frame.images.create_target(
                image,
                px.0,
                px.1,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            ) {
                Ok(t) => t,
                Err(_) => return,
            },
        };
        if target.pin_frame(frame.pins).is_err() {
            return;
        }
        let device = frame.context.shared_device();
        if self
            .renderer
            .as_ref()
            .is_none_or(|(d, _)| !Arc::ptr_eq(d, &device))
        {
            self.renderer = Some((
                device.clone(),
                Renderer::new(
                    &device,
                    frame.context.queue(),
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                ),
            ));
            // 设备重建后图片需重新上传
            if self.image_name.is_some() && self.pending_image.is_none() {
                self.notice = "GPU 设备重建，请重新拖放图片".into();
                self.dirty = true;
            }
        }
        if let Some(img) = self.pending_image.take() {
            let (_, renderer) = self.renderer.as_mut().unwrap();
            renderer.set_image(
                &device,
                frame.context.queue(),
                &img.rgba,
                img.width,
                img.height,
            );
            let _ = img.name;
        }
        let (_, renderer) = self.renderer.as_mut().unwrap();
        renderer.render_into(
            &device,
            frame.encoder,
            frame.context.queue(),
            target.view(),
            &self.state,
            size.x.round() as u32,
            size.y.round() as u32,
            px.0,
            px.1,
        );
    }

    fn needs_continuous_redraw(&self) -> bool {
        true
    }

    fn frame_policy(&self) -> FramePolicy {
        FramePolicy::fixed(60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarative_panel_builds_and_syncs() {
        let mut lab = Lab::init();
        lab.switch(Effect::Ash);
        lab.sync();
        assert_eq!(lab.state.effect, Effect::Ash);
        lab.state.set_param(0, 300.0);
        lab.sync();
        assert!(lab.state.params_json().contains("\"wind\":300.0000"));
        // 面板中文标签 + 注释已同步进 view model
        lab.switch(Effect::CrumpleDissolve);
        lab.sync();
        match lab.ui.view_model().get("p9Name") {
            Some(UiValue::Text(t)) => assert_eq!(t, "法线柔和"),
            other => panic!("p9Name={other:?}"),
        }
    }
}
