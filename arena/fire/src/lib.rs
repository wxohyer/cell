//! 独立营火试炼。模拟和控件状态随 Arena 窗口释放。

mod flow;
mod gpu;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use eui::{
    Button, DeclarativeUi, FontAtlas, ThemeDefinition, UiAction, UiActionKind, UiActionValue,
    UiFrame, UiInputFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{ImageViewport, ImageViewportAction, ViewportIntent};
use eui_winit::{EuiApplication, FrameOutput, FramePolicy, HostFrameStats, UiGpuFrame, WindowSpec};
use math::{Vec2, Vec3};
use web_time::Instant;

use crate::gpu::{FireGpu, TARGET_FORMAT, Uniform};

const DT: Duration = Duration::from_nanos(16_666_667);

pub fn run() -> anyhow::Result<()> {
    eui_winit::run_app::<FireLab>(
        WindowSpec::new("Cell · 火焰试炼", (1152, 760)).with_min_size(710, 420),
    )
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    run().map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Reset,
    Step,
}

struct Playback {
    playing: bool,
    emitter: bool,
    tick: u64,
    request: Option<Turn>,
    accrued: Duration,
    last_frame: Option<Instant>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            playing: true,
            emitter: true,
            tick: 0,
            request: None,
            accrued: Duration::ZERO,
            last_frame: None,
        }
    }
}

impl Playback {
    fn plan(&mut self, now: Instant) -> Option<Turn> {
        let elapsed = self
            .last_frame
            .replace(now)
            .map_or(Duration::ZERO, |last| now - last);
        if self.playing {
            self.accrued = (self.accrued + elapsed.min(DT * 2)).min(DT * 2);
        }
        self.request
            .or_else(|| (self.playing && self.accrued >= DT).then_some(Turn::Step))
    }

    fn submitted(&mut self, turn: Turn) {
        self.request = None;
        match turn {
            Turn::Reset => {
                self.tick = 0;
                self.accrued = Duration::ZERO;
            }
            Turn::Step => {
                self.tick += 1;
                self.accrued = self.accrued.saturating_sub(DT);
            }
        }
    }

    fn pause_or_play(&mut self, playing: bool) {
        self.playing = playing;
        self.last_frame = None;
        self.accrued = Duration::ZERO;
    }
}

struct Camera {
    yaw: f32,
    pitch: f32,
    distance: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: -0.66,
            pitch: 0.14,
            distance: 6.76,
        }
    }
}

impl Camera {
    fn navigate(&mut self, intent: ViewportIntent) {
        match intent {
            ViewportIntent::Orbit(delta) => {
                self.yaw = (self.yaw - delta.x * 0.008).rem_euclid(std::f32::consts::TAU);
                self.pitch = (self.pitch + delta.y * 0.008).clamp(-0.075, 1.38);
            }
            ViewportIntent::Zoom(delta) => {
                self.distance =
                    (self.distance * (delta.y * 0.0025).clamp(-1.0, 1.0).exp()).clamp(3.0, 15.0);
            }
            _ => {}
        }
    }

    fn pose(&self) -> [[f32; 4]; 4] {
        let target = Vec3::new(0., 1.44, 0.);
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let outward = Vec3::new(sin_yaw * cos_pitch, sin_pitch, cos_yaw * cos_pitch);
        let forward = -outward;
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward);
        [target + outward * self.distance, forward, right, up].map(|v| [v.x, v.y, v.z, 0.])
    }
}

struct Controls {
    viewport: WidgetId,
    play: WidgetId,
    emitter: WidgetId,
    wind: WidgetId,
    view: WidgetId,
}

struct FireLab {
    ui: DeclarativeUi,
    controls: Controls,
    camera: Camera,
    playback: Playback,
    gpu: Option<FireGpu>,
    encoded_turn: Option<(Turn, f32)>,
    wind: f32,
    view: u32,
    light: f32,
    error: Option<String>,
    refresh_status: bool,
    timing: Timing,
    focused: bool,
}

#[derive(Default)]
struct Timing {
    start: Option<(Instant, u64)>,
    previous: Option<Instant>,
    intervals: Vec<f64>,
    label: String,
}

impl Timing {
    fn observe(&mut self, tick: u64, playing: bool) -> bool {
        if !playing {
            self.start = None;
            self.previous = None;
            self.intervals.clear();
            return false;
        }
        let now = Instant::now();
        let (start, first_tick) = *self.start.get_or_insert((now, tick));
        if tick < first_tick {
            self.start = Some((now, tick));
            self.previous = Some(now);
            self.intervals.clear();
            return false;
        }
        if let Some(previous) = self.previous.replace(now) {
            self.intervals.push((now - previous).as_secs_f64() * 1000.0);
        }
        let seconds = (now - start).as_secs_f64();
        if seconds < 5.0 {
            return false;
        }
        self.intervals.sort_unstable_by(f64::total_cmp);
        let frames = self.intervals.len();
        let fps = frames as f64 / seconds;
        let ticks = (tick - first_tick) as f64 / seconds;
        let p95 = self.intervals[(frames * 95).div_ceil(100) - 1];
        self.label = format!("{fps:.1} FPS  ·  {ticks:.1} 步/秒  ·  P95 {p95:.1} ms");
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(output) = std::env::var_os("CELL_FIRE_LAB_METRICS") {
            use std::{fs::OpenOptions, io::Write};
            let sample = format!(
                "火焰试炼测量 {seconds:.3} s · {fps:.3} FPS · {ticks:.3} 步/秒 · P95 {p95:.3} ms"
            );
            if output == "1" {
                eprintln!("{sample}");
            } else if let Err(error) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(output)
                .and_then(|mut log| writeln!(log, "{sample}"))
            {
                eprintln!("火焰试炼测量日志写入失败 · {error}");
            }
        }
        self.start = Some((now, tick));
        self.intervals.clear();
        true
    }
}

impl FireLab {
    fn action(&mut self, action: &UiAction) {
        if let Some(viewport) = ImageViewportAction::from_ui(action, self.controls.viewport) {
            self.camera.navigate(viewport.intent());
        }
        if action.kind == UiActionKind::Activated {
            match self.ui.command_for(action.source) {
                Some("play") => {
                    self.playback.pause_or_play(!self.playback.playing);
                    self.refresh_status = true;
                }
                Some("step") => {
                    self.playback.pause_or_play(false);
                    if self.playback.request.is_none() {
                        self.playback.request = Some(Turn::Step);
                    }
                    self.refresh_status = true;
                }
                Some("reset") => {
                    self.playback.request = Some(Turn::Reset);
                    self.timing = Timing::default();
                }
                Some("emitter") => {
                    self.playback.emitter = !self.playback.emitter;
                    self.refresh_status = true;
                }
                Some("camera") => self.camera = Camera::default(),
                _ => {}
            }
        }
        match &action.value {
            UiActionValue::Number(value)
                if action.source == self.controls.wind && value.is_finite() =>
            {
                self.wind = value.clamp(-1.0, 1.0) as f32;
                self.refresh_status = true;
            }
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            } if action.source == self.controls.view => {
                self.view = match value.as_str() {
                    "flame" => 1,
                    "smoke" => 2,
                    "heat" => 3,
                    _ => 0,
                };
            }
            _ => {}
        }
    }

    fn sync_ui(&mut self) {
        let play = if self.playback.playing {
            "暂停"
        } else {
            "播放"
        };
        let emitter = if self.playback.emitter {
            "熄火"
        } else {
            "点火"
        };
        for (id, text) in [(self.controls.play, play), (self.controls.emitter, emitter)] {
            let scene = self.ui.runtime_mut().scene_mut();
            let unchanged = scene.with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Button>()
                    .is_some_and(|button| button.label() == text)
            }) == Some(true);
            if !unchanged {
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                        button.set_label(text);
                    }
                });
            }
        }
        let status = self.error.clone().unwrap_or_else(|| {
            let state = if self.playback.playing {
                "播放中"
            } else {
                "已暂停"
            };
            format!(
                "{state}  ·  {:.2} s  ·  第 {} 步",
                self.playback.tick as f64 * DT.as_secs_f64(),
                self.playback.tick
            )
        });
        self.ui
            .view_model_mut()
            .insert("status".into(), UiValue::Text(status));
        self.ui
            .view_model_mut()
            .insert("wind".into(), UiValue::Text(format!("{:+.2}", self.wind)));
        let timing = if self.playback.playing && self.focused {
            self.timing.label.clone()
        } else {
            String::new()
        };
        self.ui
            .view_model_mut()
            .insert("timing".into(), UiValue::Text(timing));
        self.ui.apply_bindings();
        self.refresh_status = false;
    }

    fn encode(&mut self, frame: &mut UiGpuFrame<'_>) -> Result<(), String> {
        let Some((image, size)) =
            self.runtime()
                .scene()
                .with_widget(self.controls.viewport, |widget| {
                    let view = widget
                        .as_any()
                        .downcast_ref::<ImageViewport>()
                        .expect("fire viewport");
                    (view.image_id(), widget.bounds().size())
                })
        else {
            return Ok(());
        };
        if size.x <= 0. || size.y <= 0. {
            return Ok(());
        }
        // 高分屏限制渲染像素数，并保留视口宽高比。
        let scale = frame.scale_factor.min((840. / size.x).min(600. / size.y));
        let size_px = (
            (size.x * scale).ceil() as u32,
            (size.y * scale).ceil() as u32,
        );
        let target = match frame.images.get(image) {
            Some(target) if target.size() == size_px => target.clone(),
            _ => frame
                .images
                .create_target(image, size_px.0, size_px.1, TARGET_FORMAT)
                .map_err(|error| format!("视口初始化失败 · {error}"))?,
        };
        target
            .pin_frame(frame.pins)
            .map_err(|error| format!("视口预算不足 · {error}"))?;
        frame
            .resources
            .reserve_dynamic_upload(size_of::<Uniform>() as u64)
            .map_err(|error| format!("帧上传延期 · {error}"))?;

        let device = frame.context.shared_device();
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.device, &device))
        {
            if self.gpu.is_some() {
                self.playback.request = Some(Turn::Reset);
            }
            self.gpu = Some(FireGpu::new(device));
        }
        let turn = self.playback.plan(Instant::now());
        let tick = match turn {
            Some(Turn::Reset) => 0,
            Some(Turn::Step) => self.playback.tick + 1,
            None => self.playback.tick,
        };
        let time = tick as f32 * DT.as_secs_f32();
        let light = match turn {
            Some(Turn::Reset) => 0.0,
            Some(Turn::Step) if self.playback.emitter => (self.light + 0.15).min(1.0),
            Some(Turn::Step) => self.light * 0.89,
            None => self.light,
        };
        let [eye, forward, right, up] = self.camera.pose();
        let lens = (20.0_f32.to_radians()).tan();
        let uniform = Uniform {
            eye,
            forward,
            right,
            up,
            optics: [
                lens * size.x / size.y,
                lens,
                self.view as f32,
                light * (0.91 + 0.09 * (time * 17.).sin()),
            ],
            simulation: [
                time,
                DT.as_secs_f32(),
                f32::from(u8::from(self.playback.emitter)),
                self.wind,
            ],
            control: [
                u32::from(turn == Some(Turn::Reset)),
                size_px.0,
                size_px.1,
                0,
            ],
        };
        self.gpu.as_ref().expect("GPU initialized").encode(
            frame.encoder,
            frame.context.queue(),
            target.view(),
            &uniform,
            turn.is_some(),
        );
        self.encoded_turn = turn.map(|turn| (turn, light));
        Ok(())
    }
}

impl EuiApplication for FireLab {
    fn init() -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories)
            .expect("register fire controls");
        let ui = DeclarativeUi::new_with_theme(
            include_str!("../ui/lab.eui.xml"),
            include_str!("../ui/lab.eui.css"),
            &factories,
            BTreeMap::new(),
            ThemeDefinition::dark().resolve().expect("Cell dark theme"),
            FontAtlas::default(),
        )
        .expect("build fire trial UI");
        let id = |name| ui.output().id(name).expect("fire control ID");
        let controls = Controls {
            viewport: id("viewport"),
            play: id("play"),
            emitter: id("emitter"),
            wind: id("wind"),
            view: id("view"),
        };
        let mut lab = Self {
            ui,
            controls,
            camera: Camera::default(),
            playback: Playback::default(),
            gpu: None,
            encoded_turn: None,
            wind: 0.16,
            view: 0,
            light: 0.,
            error: None,
            refresh_status: true,
            timing: Timing::default(),
            focused: true,
        };
        lab.sync_ui();
        lab
    }

    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        if let Some(focused) = input.window_focused()
            && self.focused != focused
        {
            self.focused = focused;
            self.timing = Timing::default();
            self.refresh_status = true;
        }
        if self.refresh_status {
            self.sync_ui();
        }
        self.runtime_mut().update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        for action in &frame.actions {
            self.action(action);
        }
        let changed = self.refresh_status;
        let mesh = if changed {
            self.sync_ui();
            self.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        FrameOutput::new(mesh, frame.mesh_changed || changed)
    }

    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        self.encoded_turn = None;
        let error = self.encode(frame).err();
        if error != self.error {
            if let Some(error) = &error {
                eprintln!("Fire Lab · {error}");
            }
            self.error = error;
            self.refresh_status = true;
        }
    }

    fn observe_host_frame(&mut self, _: HostFrameStats) {
        if let Some((turn, light)) = self.encoded_turn.take() {
            self.gpu.as_mut().expect("submitted fire field").submitted();
            self.playback.submitted(turn);
            self.light = light;
            self.refresh_status |= turn == Turn::Reset
                || !self.playback.playing
                || self.playback.tick.is_multiple_of(30);
        }
        self.refresh_status |= self
            .timing
            .observe(self.playback.tick, self.playback.playing && self.focused);
    }

    fn frame_policy(&self) -> FramePolicy {
        if self.playback.playing {
            FramePolicy::Max
        } else {
            FramePolicy::Dirty
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.playback.playing || self.playback.request.is_some() || self.refresh_status
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn rejected_frame_does_not_advance_the_clock() {
        let now = Instant::now();
        let mut playback = Playback::default();
        assert_eq!(playback.plan(now), None);
        assert_eq!(playback.plan(now + DT), Some(Turn::Step));
        assert_eq!(playback.tick, 0);
        assert_eq!(playback.plan(now + DT), Some(Turn::Step));
        playback.submitted(Turn::Step);
        assert_eq!(playback.tick, 1);
        assert_eq!(playback.plan(now + DT), None);
    }

    #[test]
    fn paused_playback_advances_only_on_a_submitted_single_step() {
        let now = Instant::now();
        let mut playback = Playback::default();
        playback.pause_or_play(false);
        assert_eq!(playback.plan(now), None);
        playback.request = Some(Turn::Step);
        assert_eq!(playback.plan(now + DT), Some(Turn::Step));
        playback.submitted(Turn::Step);
        assert_eq!(playback.tick, 1);
        assert_eq!(playback.plan(now + 60 * DT), None);
        playback.request = Some(Turn::Reset);
        assert_eq!(playback.plan(now + 61 * DT), Some(Turn::Reset));
        playback.submitted(Turn::Reset);
        assert_eq!(playback.tick, 0);
        assert_eq!(playback.plan(now + 62 * DT), None);
    }

    #[test]
    fn eui_layout_exposes_the_fire_viewport_and_controls() {
        let mut lab = FireLab::init();
        let size = Vec2::new(710.0, 420.0);
        let frame = lab.update(&UiInputFrame::default(), size);
        lab.process_frame(frame, size);
        let scene = lab.runtime().scene();
        assert!(
            scene
                .with_widget(lab.controls.viewport, |widget| {
                    let bounds = widget.bounds().size();
                    widget.as_any().is::<ImageViewport>() && bounds.x >= 485.0 && bounds.y >= 310.0
                })
                .unwrap()
        );
        assert_eq!(
            scene
                .with_widget(lab.controls.play, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Button>()
                        .unwrap()
                        .label()
                        .to_owned()
                })
                .as_deref(),
            Some("暂停")
        );
    }
}
