//! Standalone, transient shallow-water experiment. No project or authoring state.
mod gpu;
mod playback;
use cell_fluid::Scene;
use eui::{
    Button, DeclarativeUi, FontAtlas, ThemeDefinition, UiAction, UiActionKind, UiActionValue,
    UiFrame, UiInputFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{ImageViewport, ImageViewportAction, ViewportIntent};
use eui_winit::{EuiApplication, FrameOutput, FramePolicy, HostFrameStats, UiGpuFrame, WindowSpec};
use gpu::{Camera, FluidGpu};
use math::Vec2;
use playback::Trial;
use std::{collections::BTreeMap, sync::Arc};

pub fn run() -> anyhow::Result<()> {
    eui_winit::run_app::<Lab>(
        WindowSpec::new("Cell · Fluid Lab", (1220, 804)).with_min_size(960, 580),
    )
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    run().map_err(|e| wasm_bindgen::JsValue::from_str(&e.to_string()))
}

struct Lab {
    ui: DeclarativeUi,
    trial: Trial,
    view: u32,
    camera: Camera,
    gpu: Option<FluidGpu>,
    encoded: bool,
    dirty: bool,
    failure: Option<String>,
    viewport_error: Option<String>,
    fps: f64,
}

impl Lab {
    fn id(&self, key: &str) -> WidgetId {
        self.ui.output().id(key).expect("Fluid Lab control")
    }

    fn viewport_size(&self) -> Vec2 {
        self.runtime()
            .scene()
            .with_widget(self.id("viewport"), |w| w.bounds().size())
            .unwrap_or_default()
    }

    fn action(&mut self, action: &UiAction) -> Result<(), cell_fluid::Error> {
        let src = action.source;
        if let Some(a) = ImageViewportAction::from_ui(action, self.id("viewport")) {
            match a.intent() {
                ViewportIntent::Activate(p) => {
                    let size = self.viewport_size();
                    let uv = Vec2::new(p.x / size.x, p.y / size.y);
                    if let Some(point) = self.camera.pick(uv, size.x / size.y, &self.trial.sim) {
                        self.trial.pulse(point)?;
                    }
                }
                intent => self.camera.navigate(intent),
            }
        } else if action.kind == UiActionKind::Activated {
            match self.ui.command_for(src) {
                Some("play") => self.trial.play(!self.trial.playing),
                Some("step") => self.trial.single(),
                Some("reset") => self
                    .trial
                    .restart(self.trial.sim.n(), self.trial.sim.scene())?,
                Some("camera") => self.camera = Camera::default(),
                Some("pulse") => {
                    let point = match self.trial.sim.scene() {
                        Scene::Baffle => [2., 4.],
                        Scene::Inlet => [0.7, 4.],
                        _ => [4., 4.],
                    };
                    self.trial.pulse(point)?;
                }
                _ => return Ok(()),
            }
        } else {
            match &action.value {
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } if src == self.id("scene") => {
                    let scene = match key.as_str() {
                        "still" => Scene::Still,
                        "ripples" => Scene::Ripples,
                        "dam" => Scene::Dam,
                        "baffle" => Scene::Baffle,
                        "inlet" => Scene::Inlet,
                        _ => return Ok(()),
                    };
                    self.trial.restart(self.trial.sim.n(), scene)?;
                }
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } if src == self.id("resolution") => {
                    if let Ok(n @ (64 | 128 | 256)) = key.parse::<usize>() {
                        self.trial.restart(n, self.trial.sim.scene())?;
                    }
                }
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } if src == self.id("view") => {
                    self.view = match key.as_str() {
                        "depth" => 1,
                        "velocity" => 2,
                        "grid" => 3,
                        _ => 0,
                    };
                }
                UiActionValue::Bool(b) if src == self.id("repeat") => self.trial.repeat = *b,
                UiActionValue::Number(v) if v.is_finite() => {
                    let v = (*v as f32 * 100.).round() / 100.;
                    if src == self.id("inflow") {
                        self.trial.sim.controls.inflow = v;
                    } else if src == self.id("outflow") {
                        self.trial.sim.controls.outflow = v;
                    } else if src == self.id("ax") {
                        self.trial.sim.controls.force[0] = v;
                    } else if src == self.id("az") {
                        self.trial.sim.controls.force[1] = v;
                    } else if src == self.id("drag") {
                        self.trial.sim.controls.damping = v;
                    }
                }
                _ => return Ok(()),
            }
        }
        self.failure = None;
        self.dirty = true;
        Ok(())
    }

    fn fail(&mut self, error: cell_fluid::Error) {
        self.failure = Some(error.to_string());
        self.trial.play(false);
        self.dirty = true;
    }

    fn sync(&mut self) {
        let playing = self.trial.playing;
        let (label, icon) = if playing {
            ("暂停", "cell/actions/pause")
        } else {
            ("播放", "cell/actions/play")
        };
        let play = self.id("play");
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(play, |widget| {
                let b = widget.as_any_mut().downcast_mut::<Button>().unwrap();
                if b.label() != label {
                    b.set_label(label);
                    b.set_icon_ref(Some(eui::IconRef::parse(icon).unwrap()));
                }
            });
        let s = self.trial.sim.stats();
        let c = self.trial.sim.controls;
        let cost = self
            .trial
            .p95()
            .map_or_else(|| "—".to_owned(), |v| format!("{v:.2} ms"));
        let state = if playing { "运行中" } else { "已暂停" };
        let hint = match self.view {
            1 => "水深　深蓝 0 m → 红色 1.2 m 及以上",
            2 => "流速　深蓝 0 m/s → 红色 1.5 m/s 及以上",
            3 => "网格线对应求解单元　·　拖动旋转　/　滚轮缩放",
            _ => "单击水面施加扰动　/　拖动旋转　/　滚轮缩放",
        };
        let notice = self
            .viewport_error
            .clone()
            .or_else(|| self.failure.clone())
            .unwrap_or_else(|| {
                format!(
                    "{state}   ·   第 {} 步   ·   {} 子步       {hint}",
                    s.step, s.substeps
                )
            });
        let perf = if playing && self.fps > 0. {
            format!("{:.0} FPS    ·    ", self.fps)
        } else {
            String::new()
        };
        let model = self.ui.view_model_mut();
        for (key, text) in [
            ("notice", notice),
            (
                "performance",
                format!(
                    "{perf}{} × {}    ·    浅水模型",
                    self.trial.sim.n(),
                    self.trial.sim.n()
                ),
            ),
            ("time", format!("{:.2} s", s.step as f64 / 60.)),
            ("volume", format!("{:.2} m³", s.volume)),
            ("depth", format!("{:.3} m", s.max_depth)),
            ("speed", format!("{:.2} m/s", s.max_speed)),
            ("cost", cost),
            ("added", format!("{:.3} m³", s.inflow)),
            ("removed", format!("{:.3} m³", s.outflow)),
            ("error", format!("{:+.3} L", s.error * 1000.)),
        ] {
            model.insert(key.into(), UiValue::Text(text));
        }
        for (name, value, unit) in [
            ("inflow", c.inflow, "m³/s"),
            ("outflow", c.outflow, "m³/s"),
            ("ax", c.force[0], "m/s²"),
            ("az", c.force[1], "m/s²"),
            ("drag", c.damping, "/s"),
        ] {
            model.insert(name.into(), UiValue::Number(value.into()));
            model.insert(
                format!("{name}Text"),
                UiValue::Text(format!("{value:.2} {unit}")),
            );
        }
        model.insert("repeat".into(), UiValue::Bool(self.trial.repeat));
        self.ui.apply_bindings();
        self.dirty = false;
    }

    fn encode(&mut self, frame: &mut UiGpuFrame<'_>) -> anyhow::Result<()> {
        let size = self.viewport_size();
        if size.x <= 0. || size.y <= 0. {
            return Ok(());
        }
        let image = self
            .runtime()
            .scene()
            .with_widget(self.id("viewport"), |w| {
                w.as_any()
                    .downcast_ref::<ImageViewport>()
                    .unwrap()
                    .image_id()
            })
            .unwrap();
        let scale = frame.scale_factor.min(1800. / size.x).min(1400. / size.y);
        let px = (
            (size.x * scale).ceil() as u32,
            (size.y * scale).ceil() as u32,
        );
        let target = match frame.images.get(image) {
            Some(t) if t.size() == px => t.clone(),
            _ => frame
                .images
                .create_target(image, px.0, px.1, gpu::TARGET_FORMAT)
                .map_err(|e| anyhow::anyhow!("视口初始化失败 {e}"))?,
        };
        target
            .pin_frame(frame.pins)
            .map_err(|e| anyhow::anyhow!("视口资源不足 {e}"))?;
        frame
            .resources
            .reserve_dynamic_upload(gpu::upload_bytes(&self.trial.sim))
            .map_err(|e| anyhow::anyhow!("上传延期 {e}"))?;
        let device = frame.context.shared_device();
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.device, &device))
        {
            self.gpu = Some(FluidGpu::new(device));
        }
        self.gpu.as_mut().unwrap().encode(
            frame.encoder,
            frame.context.queue(),
            target.view(),
            px,
            &self.trial.sim,
            self.camera,
            self.view,
        );
        self.encoded = true;
        Ok(())
    }
}

impl EuiApplication for Lab {
    fn init() -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).unwrap();
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("Cell icons"))
            .unwrap();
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
            ThemeDefinition::dark().resolve().unwrap(),
            resources,
        )
        .expect("Fluid Lab layout");
        let mut lab = Self {
            ui,
            trial: Trial::new(128, Scene::Ripples).unwrap(),
            view: 0,
            camera: Camera::default(),
            gpu: None,
            encoded: false,
            dirty: true,
            failure: None,
            viewport_error: None,
            fps: 0.,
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
    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        if self.dirty {
            self.sync();
        }
        self.runtime_mut().update_with_input(size, input)
    }
    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        for action in &frame.actions {
            if let Err(e) = self.action(action) {
                self.fail(e);
            }
        }
        if self.dirty {
            self.sync();
            FrameOutput::new(self.runtime_mut().render(size), true)
        } else {
            FrameOutput::new(frame.mesh, frame.mesh_changed)
        }
    }
    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        self.encoded = false;
        let error = self.encode(frame).err().map(|e| e.to_string());
        if self.viewport_error != error {
            self.viewport_error = error;
            self.dirty = true;
        }
    }
    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        if !std::mem::take(&mut self.encoded) {
            return;
        }
        let elapsed = stats.frame_interval_ms;
        if elapsed > 0. && elapsed < 250. {
            self.fps = if self.fps == 0. {
                1000. / elapsed
            } else {
                self.fps * 0.94 + 0.06 * 1000. / elapsed
            };
        }
        match self.trial.presented(elapsed) {
            Ok(count) if count > 0 => {
                let tick = self.trial.sim.stats().step;
                self.dirty |= !self.trial.playing || tick % 10 < u64::from(count);
            }
            Err(e) => self.fail(e),
            _ => {}
        }
    }
    fn frame_policy(&self) -> FramePolicy {
        if self.trial.playing {
            FramePolicy::fixed(60)
        } else {
            FramePolicy::Dirty
        }
    }
    fn needs_continuous_redraw(&self) -> bool {
        self.dirty || self.trial.playing || self.trial.pending
    }
}

#[cfg(test)]
mod tests;
